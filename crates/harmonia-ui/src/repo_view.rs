//! Repository aperto: apertura, status e riferimenti caricati in background; sidebar e riepilogo.
//!
//! Sequenza: `open` (pochi ms) → in parallelo history (streaming) e status + refs. Nessuna I/O sul thread UI.

use harmonia_i18n::tr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::RichText;
use egui::Stroke;
use harmonia_core::repo::{
    BisectMark, BisectStep, Change, Divergence, GitPath, Head, InProgress, Integration, Refs, RepoHandle,
    RepoStatus, ResetMode, Sequence, Submodule, SubmoduleState,
};
use harmonia_git::{DIVERGENCE_CAP, GitBackend};
use harmonia_theme::Theme;
use harmonia_workspace::JobRunner;

use crate::compare_view::CompareView;
use crate::detail_view::DetailView;
use crate::gitignore::GitignoreEditor;
use crate::history_view::{HistoryAction, HistoryView};
use crate::rebase_dialog::RebaseDialog;
use crate::reflog_view::{ReflogAction, ReflogView};
use crate::repo_watch::{self, RepoWatch};
use crate::reset_dialog::ResetDialog;
use crate::task::Task;
use crate::text_menu::{TextMenuExt, focus_on_open, submitted};
use crate::working_copy_view::WorkingCopyView;

#[derive(Debug)]
struct RepoInfo {
    status: RepoStatus,
    refs: Refs,
    submodules: Vec<Submodule>,
    elapsed: Duration,
}

type InfoResult = Result<RepoInfo, String>;

/// Vista dell'area centrale di un repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    History,
    WorkingCopy,
    /// History o blame di un file.
    File,
    /// Confronto tra due revisioni.
    Compare,
    Reflog,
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
    Tag {
        name: String,
        message: String,
        push: bool,
        /// Commit su cui creare il tag; `None` = HEAD.
        target: Option<String>,
    },
    DeleteTag {
        name: String,
        /// Elimina anche sul remote preferito.
        remote: bool,
    },
    /// Checkout di un branch remoto: crea il branch locale `name` che lo segue.
    TrackRemote {
        /// Nome completo del branch remoto (`origin/x`).
        remote_branch: String,
        name: String,
    },
}

impl BranchDialog {
    /// C'è del testo scritto dall'utente (i nomi proposti non contano).
    fn dirty(&self) -> bool {
        // Nome proposto per un branch remoto: `origin/x` → `x`.
        let proposed = |remote: &str, name: &str| remote.split_once('/').is_some_and(|(_, n)| n == name);
        match self {
            Self::New { name, start, .. } => {
                !name.trim().is_empty() && !start.as_deref().is_some_and(|s| proposed(s, name))
            }
            Self::Rename { old, new } => new != old,
            Self::Tag { name, message, .. } => !name.trim().is_empty() || !message.trim().is_empty(),
            Self::TrackRemote { remote_branch, name } => !proposed(remote_branch, name),
            Self::Delete { .. } | Self::DeleteTag { .. } => false,
        }
    }
}

/// Azioni sui submodule raccolte durante il disegno della barra laterale.
enum SubAction {
    Open(PathBuf),
    /// Inizializza e aggiorna; vuoto: tutti.
    Update(Vec<GitPath>),
}

/// Azioni sui tag raccolte durante il disegno della barra laterale.
enum TagAction {
    Reveal(harmonia_core::Oid),
    Checkout(String),
    Push(String),
}

/// Remote preferito del repo aperto: `origin` se esiste, altrimenti il primo.
fn preferred_remote(info: Option<&RepoInfo>) -> Option<String> {
    info.and_then(|i| harmonia_core::repo::preferred_remote(i.refs.remotes.iter().map(|r| r.name.as_str())))
        .map(str::to_owned)
}

/// Finestre per le operazioni sui remote.
#[derive(Debug, Clone)]
enum RemoteDialog {
    Add {
        name: String,
        url: String,
        fetch: bool,
    },
    Rename {
        old: String,
        new: String,
    },
    SetUrl {
        name: String,
        url: String,
        /// URL di push separato; vuoto = uguale a quello di fetch.
        push_url: String,
        had_push_url: bool,
    },
}

impl RemoteDialog {
    /// C'è del testo scritto dall'utente (i valori proposti non contano).
    fn dirty(&self, info: Option<&RepoInfo>) -> bool {
        match self {
            Self::Add { name, url, .. } => !url.trim().is_empty() || !matches!(name.trim(), "" | "origin"),
            Self::Rename { old, new } => new != old,
            Self::SetUrl {
                name, url, push_url, ..
            } => info
                .and_then(|i| i.refs.remotes.iter().find(|r| &r.name == name))
                .is_some_and(|r| {
                    let push = r.push_url.as_ref().filter(|p| Some(*p) != r.fetch_url.as_ref());
                    url.as_str() != r.fetch_url.as_deref().unwrap_or_default()
                        || push_url.as_str() != push.map_or("", String::as_str)
                }),
        }
    }
}

/// Nome di remote accettabile: le regole dei branch, senza `/` (git li accetta, ma confondono `remote/branch`).
fn valid_remote_name(name: &str) -> bool {
    valid_branch_name(name) && !name.contains('/')
}

#[derive(Debug)]
struct OpenRepo {
    handle: RepoHandle,
    history: HistoryView,
    detail: DetailView,
    working: WorkingCopyView,
    mode: Mode,
    branch_dialog: Option<BranchDialog>,
    remote_dialog: Option<RemoteDialog>,
    confirm: Option<RepoConfirm>,
    stash_dialog: Option<StashDialog>,
    /// Stash mostrato nel pannello di dettaglio.
    stash_shown: Option<harmonia_core::Oid>,
    file: Option<crate::file_view::FileView>,
    compare: Option<CompareView>,
    /// Confronto chiesto da un menu (base, target), aperto al prossimo `poll`.
    compare_request: Option<(String, String)>,
    reflog: Option<ReflogView>,
    reset_dialog: Option<ResetDialog>,
    rebase_dialog: Option<RebaseDialog>,
    /// Finestre chieste dal menu della history, aperte al prossimo `poll` (serve il backend).
    reset_request: Option<harmonia_core::Oid>,
    rebase_request: Option<harmonia_core::Oid>,
    gitignore: Option<GitignoreEditor>,
    info: Option<RepoInfo>,
    info_error: Option<String>,
    refreshing: Option<Task<InfoResult>>,
    /// Una richiesta di refresh è arrivata mentre un altro era in corso: va ripetuto a fine lettura.
    refresh_again: bool,
    /// Il watcher si avvia in background (su Linux l'aggiunta ricorsiva delle watch può richiedere tempo).
    watch_starting: Option<Task<RepoWatch>>,
    watch: Option<RepoWatch>,
    /// Riempito dal job di checkout se git lo rifiuta; ritirato in `poll`.
    checkout_slot: CheckoutSlot,
    /// Checkout rifiutato da mostrare (errore di git e proposta di stash).
    checkout_failed: Option<CheckoutFailure>,
    /// Ultimo passo del bisect in corso, scritto dai job del bisect. Vuoto se il bisect è stato avviato fuori da
    /// Harmonia o prima di aprire il repo.
    bisect: BisectSlot,
}

/// Il passo, con l'HEAD lasciato da git in quel momento.
type BisectSlot = Arc<std::sync::Mutex<Option<(BisectStep, Option<Head>)>>>;

/// Checkout rifiutato da git (di solito: modifiche locali che verrebbero sovrascritte).
#[derive(Debug, Clone)]
struct CheckoutFailure {
    /// Branch, tag o branch remoto da prendere.
    branch: String,
    kind: CheckoutKind,
    error: String,
}

/// Che cosa si sta prendendo: ogni caso ha la sua forma di `git switch`.
#[derive(Debug, Clone)]
enum CheckoutKind {
    Local,
    /// HEAD resta staccato sul commit del tag.
    Tag,
    /// Branch remoto: nome del branch locale da creare che lo segue.
    Track(String),
}

impl CheckoutKind {
    fn run(&self, b: &dyn GitBackend, r: &RepoHandle, name: &str) -> Result<(), harmonia_git::GitError> {
        match self {
            Self::Local => b.checkout(r, name),
            Self::Tag => b.checkout_tag(r, name),
            Self::Track(local) => b.checkout_remote_branch(r, name, local),
        }
    }
}

type CheckoutSlot = Arc<std::sync::Mutex<Option<CheckoutFailure>>>;

#[derive(Debug)]
enum State {
    Opening(Task<Result<RepoHandle, String>>),
    Failed(String),
    Open(Box<OpenRepo>),
}

#[derive(Debug)]
pub struct RepoView {
    path: PathBuf,
    /// Commit da mostrare appena il repo è aperto.
    pending_reveal: Option<harmonia_core::Oid>,
    backend: Arc<dyn GitBackend>,
    runner: Arc<JobRunner>,
    state: State,
    /// Repository da aprire chiesto dalla vista (un submodule), da ritirare con [`RepoView::take_open_request`].
    open_request: Option<PathBuf>,
    /// Working copy lasciata l'ultima volta che si era in questo repo ([`RepoView::into_kept`]): torna in uso appena il
    /// repo è aperto.
    kept: Option<Box<WorkingCopyView>>,
    /// Scheda chiesta mentre il repo si stava aprendo (working copy o history).
    pending_mode: Option<Mode>,
}

/// Perché un comando sul repo non può ancora partire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReady {
    /// Apertura o prima lettura dello stato in corso: basta riprovare tra poco.
    Reading,
    Failed(String),
}

/// Oltre questa durata la lettura di status e riferimenti finisce nel log anche a livello info.
const SLOW_INFO: Duration = Duration::from_millis(200);

fn load_info(backend: &dyn GitBackend, repo: &RepoHandle) -> InfoResult {
    let started = Instant::now();
    let failed = |error: harmonia_git::GitError| {
        tracing::warn!(repo = %repo.display_name(), %error, "lettura di status e riferimenti fallita");
        error.to_string()
    };
    let status = backend.status(repo).map_err(failed)?;
    let refs = backend.refs(repo).map_err(failed)?;
    // Un `.gitmodules` rotto non deve impedire di vedere il resto.
    let submodules = backend
        .submodules(repo)
        .inspect_err(|error| tracing::warn!(%error, "lettura dei submodule"))
        .unwrap_or_default();
    let elapsed = started.elapsed();
    // Si rilegge a ogni refresh, anche automatico: nel log a livello info solo quando è lenta.
    if elapsed >= SLOW_INFO {
        tracing::info!(repo = %repo.display_name(), ?elapsed, files = status.files.len(), "status e riferimenti lenti");
    } else {
        tracing::debug!(repo = %repo.display_name(), ?elapsed, files = status.files.len(), "status e riferimenti");
    }
    Ok(RepoInfo {
        status,
        refs,
        submodules,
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
        kept: Option<Box<WorkingCopyView>>,
        ctx: &egui::Context,
    ) -> Self {
        let task = {
            let (backend, path) = (Arc::clone(&backend), path.to_path_buf());
            Task::spawn("repo-open", ctx, move || {
                backend.open(&path).map_err(|error| {
                    tracing::warn!(path = %path.display(), %error, "apertura del repository fallita");
                    error.to_string()
                })
            })
        };
        Self {
            path: path.to_path_buf(),
            pending_reveal: None,
            backend,
            runner,
            state: State::Opening(task),
            open_request: None,
            kept,
            pending_mode: None,
        }
    }

    /// Chiude la vista. Restituisce la working copy se contiene qualcosa da non perdere (un messaggio di commit, una
    /// scrittura in corso): va ridata a [`Self::open`] quando si torna in questo repo.
    pub fn into_kept(self) -> Option<Box<WorkingCopyView>> {
        let mut working = match self.state {
            State::Open(open) => Box::new(open.working),
            State::Opening(_) | State::Failed(_) => self.kept?,
        };
        working.worth_keeping().then(|| {
            working.park();
            working
        })
    }

    /// Working copy di questo repo, anche se è ancora da riaprire.
    fn working(&self) -> Option<&WorkingCopyView> {
        match &self.state {
            State::Open(open) => Some(&open.working),
            _ => self.kept.as_deref(),
        }
    }

    /// Testo scritto e non ancora usato (messaggio di commit, `.gitignore`) o scelte fatte su un conflitto.
    pub fn has_unsaved(&self) -> bool {
        self.working().is_some_and(WorkingCopyView::has_draft)
            || matches!(&self.state, State::Open(open)
                if open.gitignore.as_ref().is_some_and(GitignoreEditor::dirty))
    }

    /// Ritira i risultati dei lavori in background. Da chiamare a ogni frame (costa un lock non conteso).
    pub fn poll(&mut self, ctx: &egui::Context) {
        match &mut self.state {
            State::Opening(task) => match task.take() {
                Some(Ok(handle)) => {
                    let mut history = HistoryView::open(Arc::clone(&self.backend), handle.clone(), ctx);
                    if let Some(id) = self.pending_reveal.take() {
                        history.reveal(id);
                    }
                    let detail = DetailView::new(Arc::clone(&self.backend), handle.clone());
                    let working = match self.kept.take() {
                        Some(mut kept) => {
                            kept.resume(handle.clone());
                            *kept
                        }
                        None => WorkingCopyView::new(
                            Arc::clone(&self.backend),
                            Arc::clone(&self.runner),
                            handle.clone(),
                        ),
                    };
                    let mut open = OpenRepo {
                        handle,
                        history,
                        detail,
                        working,
                        mode: self.pending_mode.take().unwrap_or_else(start_mode),
                        branch_dialog: None,
                        remote_dialog: None,
                        confirm: None,
                        stash_dialog: None,
                        stash_shown: None,
                        file: None,
                        compare: None,
                        compare_request: None,
                        reflog: None,
                        reset_dialog: None,
                        rebase_dialog: None,
                        reset_request: None,
                        rebase_request: None,
                        gitignore: None,
                        info: None,
                        info_error: None,
                        refreshing: None,
                        refresh_again: false,
                        watch_starting: None,
                        watch: None,
                        checkout_slot: CheckoutSlot::default(),
                        bisect: BisectSlot::default(),
                        checkout_failed: None,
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
            State::Failed(_) => {}
            State::Open(open) => {
                if let Some(watch) = open.watch_starting.as_ref().and_then(Task::take) {
                    open.watch_starting = None;
                    open.watch = Some(watch);
                }
                let requested = open.watch.as_ref().map_or(0, RepoWatch::take);
                if requested & repo_watch::FULL != 0 {
                    tracing::debug!("riferimenti cambiati: ricarico la history");
                    open.reload_refs(ctx);
                }
                open.history.poll();
                if let Some(reflog) = &mut open.reflog {
                    reflog.poll();
                }
                if let Some(id) = open.reset_request.take() {
                    open.open_reset(id, &self.backend, ctx);
                }
                if let Some(id) = open.rebase_request.take() {
                    open.open_rebase(id, &self.backend, ctx);
                }
                if requested != 0 {
                    open.refresh_again = true;
                }
                // Il pannello di dettaglio mostra il commit selezionato o, se scelto dalla sidebar, uno stash.
                if open.history.selected_commit().is_some() {
                    open.stash_shown = None;
                }
                if let (Some(id), Some(info)) = (open.stash_shown, &open.info)
                    && !info.refs.stashes.iter().any(|s| s.target == id)
                {
                    open.stash_shown = None;
                }
                if open.mode == Mode::Reflog {
                    if let Some(id) = open.reflog.as_ref().and_then(ReflogView::selected_id) {
                        open.detail.select_commit(id, ctx);
                    }
                } else if let Some(id) = open.stash_shown {
                    open.detail.select(crate::detail_view::Subject::Stash(id), ctx);
                } else if let Some(id) = open.history.selected_commit() {
                    open.detail.select_commit(id, ctx);
                }
                open.detail.poll(ctx);
                let bisecting = open
                    .info
                    .as_ref()
                    .is_some_and(|i| i.status.in_progress == Some(InProgress::Bisect));
                open.history.set_bisecting(bisecting);
                open.history.set_busy(open.working.is_busy());
                if let Some(action) = open.history.take_action() {
                    open.handle_history_action(action, ctx);
                }
                if let Some((base, target)) = open.compare_request.take() {
                    match &mut open.compare {
                        Some(compare) => compare.set(base, target, ctx),
                        None => {
                            open.compare = Some(CompareView::new(
                                Arc::clone(&self.backend),
                                open.handle.clone(),
                                base,
                                target,
                                ctx,
                            ));
                        }
                    }
                    open.mode = Mode::Compare;
                }
                if let Some(compare) = &mut open.compare {
                    compare.poll(ctx);
                    if let Some(id) = compare.take_reveal() {
                        open.history.reveal(id);
                        open.mode = Mode::History;
                    }
                }
                if let Some(rules) = open.working.ignore_request.take() {
                    match &mut open.gitignore {
                        Some(editor) => editor.add_rules(rules),
                        None => open.gitignore = Some(GitignoreEditor::open(open.handle.clone(), rules, ctx)),
                    }
                }
                let request = open
                    .working
                    .file_request
                    .take()
                    .or_else(|| open.detail.file_request.take())
                    .or_else(|| open.compare.as_mut().and_then(CompareView::take_file_request));
                if let Some(request) = request {
                    open.file = Some(crate::file_view::FileView::new(
                        Arc::clone(&self.backend),
                        open.handle.clone(),
                        request,
                    ));
                    open.mode = Mode::File;
                }
                if let Some(file) = &mut open.file {
                    file.poll(ctx);
                }
                open.working.check_options(ctx);
                let after = open.working.poll();
                if let Some(failure) = open
                    .checkout_slot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
                {
                    open.checkout_failed = Some(failure);
                }
                if after.reload_history {
                    open.reload_refs(ctx);
                }
                if after.refresh_status {
                    open.refresh_again = true;
                }
                if let Some(result) = open.refreshing.as_ref().and_then(Task::take) {
                    open.refreshing = None;
                    match result {
                        Ok(info) => {
                            open.working.reload(&info.status, ctx);
                            // Bisect chiuso (anche da terminale): il suo ultimo passo non vale per il prossimo. Non con
                            // uno stato letto prima della scrittura che lo ha appena avviato.
                            if info.status.in_progress != Some(InProgress::Bisect)
                                && !open.refresh_again
                                && !open.working.is_busy()
                            {
                                *open
                                    .bisect
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                            }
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
        }
        // Repo ancora da aprire: la scrittura lasciata in corso può finire intanto.
        if let Some(kept) = &mut self.kept {
            kept.poll();
        }
    }

    /// Rilegge status e riferimenti (la history resta quella caricata).
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if let State::Open(open) = &mut self.state {
            open.refresh_again = true;
            ctx.request_repaint();
        }
    }

    /// Ricarica la history e le altre schede che dipendono dai riferimenti (nuovi commit o branch).
    pub fn reload_history(&mut self, ctx: &egui::Context) {
        if let State::Open(open) = &mut self.state {
            open.reload_refs(ctx);
        }
    }

    /// Branch corrente, upstream e remote per la finestra di pull/push.
    pub fn net_info(&self) -> Option<crate::net_dialog::NetInfo> {
        let State::Open(open) = &self.state else {
            return None;
        };
        let info = open.info.as_ref()?;
        let mut remote_branches = std::collections::BTreeMap::<String, Vec<String>>::new();
        for b in &info.refs.remote {
            remote_branches
                .entry(b.remote.clone())
                .or_default()
                .push(b.name.clone());
        }
        Some(crate::net_dialog::NetInfo {
            handle: Some(open.handle.clone()),
            branch: info.status.head.branch_name().map(str::to_owned),
            upstream: info.status.upstream.clone(),
            remotes: info.refs.remotes.iter().map(|r| r.name.clone()).collect(),
            remote_branches,
            preferred: preferred_remote(Some(info)),
            locals: info
                .refs
                .local
                .iter()
                .map(|b| (b.name.clone(), b.upstream.clone()))
                .collect(),
        })
    }

    /// Perché i comandi che usano lo stato del repo non possono partire adesso; `None` se possono.
    pub fn not_ready(&self) -> Option<NotReady> {
        match &self.state {
            State::Opening(_) => Some(NotReady::Reading),
            State::Failed(e) => Some(NotReady::Failed(e.clone())),
            State::Open(open) if open.info.is_none() => Some(
                open.info_error
                    .clone()
                    .map_or(NotReady::Reading, NotReady::Failed),
            ),
            State::Open(_) => None,
        }
    }

    pub fn remote_names(&self) -> Vec<String> {
        match &self.state {
            State::Open(open) => open
                .info
                .as_ref()
                .map(|i| i.refs.remotes.iter().map(|r| r.name.clone()).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// L'apertura è fallita: per riprovare va creata una vista nuova.
    pub fn is_failed(&self) -> bool {
        matches!(self.state, State::Failed(_))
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

    /// Dettaglio del commit o dello stash scelto, a filo dei bordi dell'area centrale: va mostrato prima del
    /// contenuto con i margini ([`Self::show_center`]).
    pub fn show_bottom(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let State::Open(open) = &mut self.state else {
            return;
        };
        let shown = match open.mode {
            Mode::History => open.history.selected_commit().is_some() || open.stash_shown.is_some(),
            Mode::Reflog => open.reflog.as_ref().and_then(ReflogView::selected_id).is_some(),
            _ => false,
        };
        if !shown {
            return;
        }
        let history = open.mode == Mode::History;
        let height = ui.available_height();
        // Sopra il pannello la lista deve restare usabile: schede, filtri (anche su due righe), intestazione,
        // margini e qualche riga. Nelle finestre basse il pannello si accorcia invece di coprirla.
        const LIST_MIN_HEIGHT: f32 = 240.0;
        // Con un merge o un rebase in corso c'è anche la sua barra, su due righe se la finestra è stretta.
        const BANNER_HEIGHT: f32 = 64.0;
        let banner = open.info.as_ref().is_some_and(|i| i.status.in_progress.is_some());
        let list_min = LIST_MIN_HEIGHT + if banner { BANNER_HEIGHT } else { 0.0 };
        let max = (height * 0.85).min(height - list_min).max(120.0);
        let commit_detail_panel = crate::layout::bottom(ui, "commit_detail", height * 0.5)
            .resizable(true)
            .size_range(120.0_f32.min(max)..=max)
            .frame(egui::Frame::new().fill(theme.ui.window_bg))
            .show(ui, |ui| {
                // Il contenuto (pannelli annidati) non chiede altezza: senza questo il pannello si
                // restringe al minimo invece di mantenere la dimensione scelta.
                ui.set_min_height(ui.available_height());
                if history {
                    open.stash_bar(ui, theme);
                }
                open.detail.show(ui, theme);
            });
        crate::layout::remember_height(ui.ctx(), "commit_detail", &commit_detail_panel);
    }

    pub fn show_center(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        match &mut self.state {
            State::Opening(_) => {
                ui.label(RichText::new(tr().repo_opening(self.path.display())).color(theme.ui.text_muted));
            }
            State::Failed(e) => {
                ui.label(RichText::new(e.as_str()).color(theme.ui.error));
            }
            State::Open(open) => {
                let ctx = ui.ctx().clone();
                open.confirm_dialog(&ctx);
                open.checkout_failed_dialog(&ctx, theme);
                open.stash_dialog_ui(&ctx);
                open.history_dialogs(&ctx, theme);
                // Qui e non nella barra laterale: le finestre aperte da menu, palette e history devono comparire anche
                // con la barra nascosta.
                branch_dialog(open, &ctx);
                remote_dialog_ui(open, &ctx);
                if let Some(editor) = &mut open.gitignore {
                    let outcome = editor.show(&ctx, theme);
                    if outcome.saved {
                        open.refresh_again = true;
                    }
                    if outcome.close {
                        open.gitignore = None;
                    }
                }
                open.in_progress_banner(ui, theme);
                let changes = open.info.as_ref().map_or(0, |i| i.status.files.len());
                let mut close_file = false;
                let mut close_compare = false;
                let mut close_reflog = false;
                crate::layout::wrapped(ui, |ui| {
                    ui.selectable_value(
                        &mut open.mode,
                        Mode::History,
                        crate::icons::label(crate::icons::Icon::History, "History"),
                    );
                    ui.selectable_value(
                        &mut open.mode,
                        Mode::WorkingCopy,
                        crate::icons::label(crate::icons::Icon::Changes, format!("Working copy  {changes}")),
                    );
                    if let Some(file) = &open.file {
                        ui.selectable_value(&mut open.mode, Mode::File, tr().repo_file_tab(file.title()));
                        if ui
                            .small_button(crate::icons::Icon::Close.rich())
                            .on_hover_text(tr().repo_close_file_tab())
                            .clicked()
                        {
                            close_file = true;
                        }
                    }
                    if open.reflog.is_some() {
                        ui.selectable_value(&mut open.mode, Mode::Reflog, "Reflog");
                        if ui
                            .small_button(crate::icons::Icon::Close.rich())
                            .on_hover_text(tr().reflog_close())
                            .clicked()
                        {
                            close_reflog = true;
                        }
                    }
                    if let Some(compare) = &open.compare {
                        ui.selectable_value(&mut open.mode, Mode::Compare, compare.title());
                        if ui
                            .small_button(crate::icons::Icon::Close.rich())
                            .on_hover_text(tr().compare_close_tab())
                            .clicked()
                        {
                            close_compare = true;
                        }
                    }
                });
                if close_file {
                    open.file = None;
                    if open.mode == Mode::File {
                        open.mode = Mode::History;
                    }
                }
                if close_reflog {
                    open.reflog = None;
                    if open.mode == Mode::Reflog {
                        open.mode = Mode::History;
                    }
                }
                if close_compare {
                    open.compare = None;
                    if open.mode == Mode::Compare {
                        open.mode = Mode::History;
                    }
                }
                ui.add_space(4.0);
                if open.mode == Mode::Compare
                    && let Some(compare) = &mut open.compare
                {
                    compare.show(ui, theme, open.info.as_ref().map(|i| &i.refs));
                    return;
                }
                if open.mode == Mode::WorkingCopy {
                    match &open.info {
                        Some(info) => open.working.show(ui, theme, &info.status),
                        None => open.no_info_label(ui, theme),
                    }
                    return;
                }
                if open.mode == Mode::File
                    && let Some(file) = &mut open.file
                {
                    file.show(ui, theme);
                    return;
                }
                if open.mode == Mode::Reflog
                    && let Some(reflog) = &mut open.reflog
                {
                    let busy = open.working.is_busy();
                    match reflog.show(ui, theme, busy) {
                        Some(ReflogAction::NewBranch(id)) => {
                            open.branch_dialog = Some(BranchDialog::New {
                                name: String::new(),
                                start: Some(id.to_string()),
                                checkout: true,
                            });
                        }
                        Some(ReflogAction::Reset(id)) => open.reset_request = Some(id),
                        None => {}
                    }
                    return;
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
                Head::Detached(id) => tr().repo_detached_at(&id.short(8)),
            };
            // Un nome lungo si accorcia: il resto della barra deve restare in vista.
            ui.scope(|ui| {
                ui.set_max_width((ui.available_width() * 0.4).max(80.0));
                let text = RichText::new(&branch).color(theme.refs.head).small().strong();
                let label = ui.add(egui::Label::new(text).truncate().show_tooltip_when_elided(false));
                if matches!(s.head, Head::Detached(_)) {
                    label.on_hover_text(format!("{branch}\n\n{}", tr().help_detached()));
                } else {
                    label.on_hover_text(&branch);
                }
            });
            if let Some(d) = s.upstream.as_ref().and_then(|u| u.divergence) {
                divergence_labels(ui, theme, d, true);
            }
            if let Some(op) = s.in_progress {
                ui.label(
                    RichText::new(tr().repo_in_progress(in_progress_label(op)))
                        .color(theme.status.conflict)
                        .small(),
                );
            }
            let n = s.files.len();
            let files = if n == 0 {
                tr().repo_clean().to_owned()
            } else {
                tr().n_changes(n)
            };
            let color = if n == 0 {
                theme.status.ok
            } else {
                theme.status.dirty
            };
            ui.label(RichText::new(files).color(color).small());
            if crate::prefs::get().show_metrics {
                ui.label(
                    RichText::new(format!("status {} ms", info.elapsed.as_millis()))
                        .color(muted)
                        .small(),
                );
            }
            ui.separator();
        }
        if let Some(e) = &open.info_error {
            status_message(ui, e, theme.ui.error);
            ui.separator();
        }
        if let Some((text, error)) = open.working.last_message() {
            status_message(ui, text, if error { theme.ui.error } else { theme.status.ok });
            ui.separator();
        }
        ui.label(RichText::new(open.history.status()).color(muted).small());
    }

    pub fn sidebar(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let State::Open(open) = &mut self.state else {
            if let State::Failed(_) = self.state {
                ui.label(RichText::new(tr().repo_unavailable()).color(muted));
            }
            return;
        };
        let Some(info) = &open.info else {
            open.no_info_label(ui, theme);
            return;
        };

        // Azioni raccolte durante il disegno e applicate dopo: lo stato letto non può essere modificato mentre lo si mostra.
        let mut history_action: Option<HistoryAction> = None;
        let mut stash_action: Option<(usize, harmonia_core::Oid, StashAction)> = None;
        let mut new_stash = false;
        let mut remote_dialog: Option<RemoteDialog> = None;
        let mut remote_action: Option<RemoteAction> = None;
        let mut tag_action: Option<TagAction> = None;
        let mut sub_action: Option<SubAction> = None;
        // Lato "da" dei confronti chiesti dai menu: il branch corrente.
        let head_name = current_branch(Some(info));
        let compare_item = |ui: &mut egui::Ui, target: String, action: &mut Option<HistoryAction>| {
            if ui
                .button(tr().compare_with(&head_name))
                .on_hover_text(tr().help_compare_merge_base())
                .clicked()
            {
                *action = Some(HistoryAction::Compare {
                    base: head_name.clone(),
                    target,
                });
                ui.close();
            }
        };
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let refs = &info.refs;
            let busy = open.working.is_busy();
            let mut dialog: Option<BranchDialog> = None;
            let mut checkout: Option<String> = None;
            section(ui, "sec-branches", true)
                .show_header(ui, |ui| {
                    ui.label(section_title(
                        ui.style(),
                        crate::icons::Icon::Branch,
                        tr().sec_branches(),
                        refs.local.len(),
                        theme,
                    ));
                    if ui
                        .add_enabled(!busy, egui::Button::new("+").small())
                        .on_hover_text(format!(
                            "{}\n\n{}",
                            tr().repo_new_branch_from_head(),
                            tr().help_head()
                        ))
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        dialog = Some(BranchDialog::New {
                            name: String::new(),
                            start: None,
                            checkout: true,
                        });
                    }
                })
                .body(|ui| {
                    let mut leaf = |ui: &mut egui::Ui, b: &harmonia_core::repo::LocalBranch, short: &str| {
                        let name = RichText::new(short);
                        let name = if b.is_head {
                            name.strong().color(theme.refs.head)
                        } else {
                            name.color(theme.ui.text)
                        };
                        let mut job = egui::text::LayoutJob::default();
                        let style = ui.style().clone();
                        let append = |job: &mut egui::text::LayoutJob, text: RichText| {
                            text.append_to(job, &style, egui::FontSelection::Default, egui::Align::Center);
                        };
                        append(&mut job, name);
                        if let Some(d) = b.upstream.as_ref().and_then(|u| u.divergence) {
                            for (icon, text, color) in divergence_parts(d, theme) {
                                append(&mut job, RichText::new(" "));
                                crate::icons::append(
                                    &mut job,
                                    &style,
                                    icon,
                                    RichText::new(text)
                                        .family(egui::FontFamily::Monospace)
                                        .color(color),
                                );
                            }
                        }
                        let row = ui.add(
                            egui::Label::new(job)
                                .selectable(false)
                                .sense(egui::Sense::click()),
                        );
                        let can_switch = !b.is_head && !busy;
                        let mut tip = b.upstream.as_ref().map_or_else(
                            || format!("{}\n\n{}", tr().repo_no_upstream(), tr().help_no_upstream()),
                            |u| format!("{}\n\n{}", tr().repo_upstream(&u.name), tr().help_upstream()),
                        );
                        if b.upstream
                            .as_ref()
                            .and_then(|u| u.divergence)
                            .is_some_and(|d| d.ahead + d.behind > 0)
                        {
                            tip = format!("{tip}\n\n{}", tr().help_divergence());
                        }
                        let mut response = row.on_hover_text(tip);
                        if can_switch {
                            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        }
                        // Doppio clic su un branch locale diverso da HEAD: checkout.
                        if response.double_clicked() && can_switch {
                            checkout = Some(b.name.clone());
                        }
                        response.context_menu(|ui| {
                            if ui
                                .add_enabled(!b.is_head && !busy, egui::Button::new("Checkout"))
                                .on_disabled_hover_text(why_disabled(busy, tr().branch_is_current()))
                                .clicked()
                            {
                                checkout = Some(b.name.clone());
                                ui.close();
                            }
                            if !b.is_head {
                                compare_item(ui, b.name.clone(), &mut history_action);
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new(tr().repo_new_branch_here()))
                                .on_disabled_hover_text(tr().wc_busy())
                                .clicked()
                            {
                                dialog = Some(BranchDialog::New {
                                    name: String::new(),
                                    start: Some(b.name.clone()),
                                    checkout: true,
                                });
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !b.is_head && !busy,
                                    egui::Button::new(tr().repo_merge_into_current()),
                                )
                                .on_hover_text(tr().help_merge())
                                .on_disabled_hover_text(why_disabled(busy, tr().branch_is_current()))
                                .clicked()
                            {
                                history_action = Some(HistoryAction::Merge(b.name.clone()));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    !b.is_head && !busy,
                                    egui::Button::new(tr().repo_rebase_current_onto()),
                                )
                                .on_hover_text(tr().help_rebase())
                                .on_disabled_hover_text(why_disabled(busy, tr().branch_is_current()))
                                .clicked()
                            {
                                history_action = Some(HistoryAction::Rebase(b.name.clone()));
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(!busy, egui::Button::new(tr().repo_rename()))
                                .on_disabled_hover_text(tr().wc_busy())
                                .clicked()
                            {
                                dialog = Some(BranchDialog::Rename {
                                    old: b.name.clone(),
                                    new: b.name.clone(),
                                });
                                ui.close();
                            }
                            if ui
                                .add_enabled(!b.is_head && !busy, egui::Button::new(tr().repo_delete()))
                                .on_disabled_hover_text(why_disabled(busy, tr().branch_is_current()))
                                .clicked()
                            {
                                dialog = Some(BranchDialog::Delete {
                                    name: b.name.clone(),
                                    force: false,
                                });
                                ui.close();
                            }
                        });
                    };
                    let tree = ui.make_persistent_id("branch-tree");
                    ref_tree(
                        ui,
                        &refs.local,
                        &|b| b.name.as_str(),
                        0,
                        tree,
                        muted,
                        &|group| group.iter().any(|b| b.is_head),
                        &mut leaf,
                    );
                });
            if let Some(name) = checkout {
                let kind = CheckoutKind::Local;
                submit_checkout(&mut open.working, &open.checkout_slot, name, kind, ui.ctx());
            }

            section(ui, "sec-remotes", true)
                .show_header(ui, |ui| {
                    ui.label(section_title(
                        ui.style(),
                        crate::icons::Icon::Remote,
                        tr().sec_remotes(),
                        refs.remotes.len(),
                        theme,
                    ));
                    if ui
                        .add_enabled(!busy, egui::Button::new("+").small())
                        .on_hover_text(tr().remote_add())
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        remote_dialog = Some(RemoteDialog::Add {
                            name: if refs.remotes.is_empty() {
                                "origin".into()
                            } else {
                                String::new()
                            },
                            url: String::new(),
                            fetch: true,
                        });
                    }
                })
                .body(|ui| {
                    for remote in &refs.remotes {
                        let branches: Vec<_> =
                            refs.remote.iter().filter(|b| b.remote == remote.name).collect();
                        let id = ui.make_persistent_id(("remote", &remote.name));
                        tree_node(
                            ui,
                            id,
                            branches.len() <= 30,
                            RichText::new(&remote.name).color(theme.refs.remote_branch),
                            |mut response| {
                                if let Some(url) = &remote.fetch_url {
                                    response = response.on_hover_text(url);
                                }
                                response.context_menu(|ui| {
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(tr().remote_fetch()))
                                        .on_disabled_hover_text(tr().wc_busy())
                                        .clicked()
                                    {
                                        remote_action = Some(RemoteAction::Fetch(remote.name.clone()));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(tr().remote_edit_url()))
                                        .on_disabled_hover_text(tr().wc_busy())
                                        .clicked()
                                    {
                                        let push = remote
                                            .push_url
                                            .clone()
                                            .filter(|p| Some(p) != remote.fetch_url.as_ref());
                                        remote_dialog = Some(RemoteDialog::SetUrl {
                                            name: remote.name.clone(),
                                            url: remote.fetch_url.clone().unwrap_or_default(),
                                            had_push_url: push.is_some(),
                                            push_url: push.unwrap_or_default(),
                                        });
                                        ui.close();
                                    }
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(tr().repo_rename()))
                                        .on_disabled_hover_text(tr().wc_busy())
                                        .clicked()
                                    {
                                        remote_dialog = Some(RemoteDialog::Rename {
                                            old: remote.name.clone(),
                                            new: remote.name.clone(),
                                        });
                                        ui.close();
                                    }
                                    if ui
                                        .add_enabled(!busy, egui::Button::new(tr().remote_remove()))
                                        .on_disabled_hover_text(tr().wc_busy())
                                        .clicked()
                                    {
                                        remote_action = Some(RemoteAction::Remove(remote.name.clone()));
                                        ui.close();
                                    }
                                });
                            },
                            |ui| {
                                let mut leaf = |ui: &mut egui::Ui,
                                                b: &&harmonia_core::repo::RemoteBranch,
                                                short: &str| {
                                    let response = ui
                                        .add(
                                            egui::Label::new(RichText::new(short).color(theme.ui.text))
                                                .selectable(false)
                                                .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text(tr().remote_checkout());
                                    // Doppio clic: checkout, come per i branch locali (stesso cursore).
                                    let response = if busy {
                                        response
                                    } else {
                                        response.on_hover_cursor(egui::CursorIcon::PointingHand)
                                    };
                                    let track = || BranchDialog::TrackRemote {
                                        remote_branch: b.full_name(),
                                        name: b.name.clone(),
                                    };
                                    if response.double_clicked() && !busy {
                                        dialog = Some(track());
                                    }
                                    response.context_menu(|ui| {
                                        if ui
                                            .add_enabled(!busy, egui::Button::new(tr().remote_checkout()))
                                            .on_disabled_hover_text(tr().wc_busy())
                                            .clicked()
                                        {
                                            dialog = Some(track());
                                            ui.close();
                                        }
                                        compare_item(ui, b.full_name(), &mut history_action);
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(tr().repo_new_branch_here()),
                                            )
                                            .on_disabled_hover_text(tr().wc_busy())
                                            .clicked()
                                        {
                                            dialog = Some(BranchDialog::New {
                                                name: b.name.clone(),
                                                start: Some(b.full_name()),
                                                checkout: true,
                                            });
                                            ui.close();
                                        }
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(tr().repo_merge_into_current()),
                                            )
                                            .on_hover_text(tr().help_merge())
                                            .on_disabled_hover_text(tr().wc_busy())
                                            .clicked()
                                        {
                                            history_action = Some(HistoryAction::Merge(b.full_name()));
                                            ui.close();
                                        }
                                    });
                                };
                                let tree = ui.make_persistent_id(("remote-tree", &remote.name));
                                ref_tree(
                                    ui,
                                    &branches,
                                    &|b| b.name.as_str(),
                                    0,
                                    tree,
                                    muted,
                                    &|_| false,
                                    &mut leaf,
                                );
                            },
                        );
                    }
                });
            let remote = preferred_remote(Some(info));
            section(ui, "sec-tags", refs.tags.len() <= 30)
                .show_header(ui, |ui| {
                    ui.label(section_title(
                        ui.style(),
                        crate::icons::Icon::Tag,
                        tr().sec_tags(),
                        refs.tags.len(),
                        theme,
                    ));
                    let can_tag = !busy && !matches!(info.status.head, Head::Unborn { .. });
                    if ui
                        .add_enabled(can_tag, egui::Button::new("+").small())
                        .on_hover_text(tr().tag_new_hint())
                        .on_disabled_hover_text(why_disabled(busy, tr().tag_needs_commit()))
                        .clicked()
                    {
                        dialog = Some(BranchDialog::Tag {
                            name: String::new(),
                            message: String::new(),
                            push: true,
                            target: None,
                        });
                    }
                })
                .body(|ui| {
                    let mut leaf = |ui: &mut egui::Ui, t: &harmonia_core::repo::Tag, short: &str| {
                        let kind = if t.annotated {
                            tr().tag_annotated()
                        } else {
                            tr().tag_lightweight()
                        };
                        let response = ui
                            .add(
                                egui::Label::new(RichText::new(short).color(theme.refs.tag))
                                    .selectable(false)
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text(format!("{kind} · {}", t.target.short(8)))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if response.clicked() {
                            tag_action = Some(TagAction::Reveal(t.target));
                        }
                        response.context_menu(|ui| {
                            if ui.button(tr().tag_show_in_history()).clicked() {
                                tag_action = Some(TagAction::Reveal(t.target));
                                ui.close();
                            }
                            if ui
                                .add_enabled(!busy, egui::Button::new("Checkout"))
                                .on_hover_text(tr().tag_checkout_hint())
                                .on_disabled_hover_text(tr().wc_busy())
                                .clicked()
                            {
                                tag_action = Some(TagAction::Checkout(t.name.clone()));
                                ui.close();
                            }
                            compare_item(ui, t.name.clone(), &mut history_action);
                            if ui
                                .add_enabled(!busy, egui::Button::new(tr().repo_new_branch_here()))
                                .on_disabled_hover_text(tr().wc_busy())
                                .clicked()
                            {
                                dialog = Some(BranchDialog::New {
                                    name: String::new(),
                                    start: Some(t.name.clone()),
                                    checkout: true,
                                });
                                ui.close();
                            }
                            if let Some(r) = &remote
                                && ui
                                    .add_enabled(!busy, egui::Button::new(tr().tag_push_to(r)))
                                    .on_disabled_hover_text(tr().wc_busy())
                                    .clicked()
                            {
                                tag_action = Some(TagAction::Push(t.name.clone()));
                                ui.close();
                            }
                            if ui.button(tr().tag_copy_name()).clicked() {
                                ui.ctx().copy_text(t.name.clone());
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(!busy, egui::Button::new(tr().repo_delete()))
                                .on_disabled_hover_text(tr().wc_busy())
                                .clicked()
                            {
                                dialog = Some(BranchDialog::DeleteTag {
                                    name: t.name.clone(),
                                    remote: false,
                                });
                                ui.close();
                            }
                        });
                    };
                    let tree = ui.make_persistent_id("tag-tree");
                    ref_tree(
                        ui,
                        &refs.tags,
                        &|t| t.name.as_str(),
                        0,
                        tree,
                        muted,
                        &|_| false,
                        &mut leaf,
                    );
                });
            if dialog.is_some() {
                open.branch_dialog = dialog;
            }

            section(ui, "sec-stash", true)
                .show_header(ui, |ui| {
                    ui.label(section_title(
                        ui.style(),
                        crate::icons::Icon::Stash,
                        tr().sec_stash(),
                        refs.stashes.len(),
                        theme,
                    ))
                    .on_hover_text(tr().help_stash());
                    let blocked = stash_blocked(&info.status);
                    if ui
                        .add_enabled(!busy && blocked.is_none(), egui::Button::new("+").small())
                        .on_hover_text(format!("{}\n\n{}", tr().repo_stash_hint(), tr().help_stash()))
                        .on_disabled_hover_text(why_disabled(busy, blocked.unwrap_or_default()))
                        .clicked()
                    {
                        new_stash = true;
                    }
                })
                .body(|ui| {
                    for s in &refs.stashes {
                        let shown = open.stash_shown == Some(s.target);
                        let (text, branch) = stash_parts(&s.message);
                        let color = if shown {
                            theme.ui.accent
                        } else if text.is_none() {
                            muted
                        } else {
                            theme.ui.text
                        };
                        let label = RichText::new(text.unwrap_or(tr().stash_untitled())).color(color);
                        let label = if text.is_none() { label.italics() } else { label };
                        let mut job = egui::text::LayoutJob::default();
                        label.append_to(
                            &mut job,
                            ui.style(),
                            egui::FontSelection::Default,
                            egui::Align::Center,
                        );
                        if let Some(b) = branch {
                            RichText::new(format!("  {b}")).small().color(muted).append_to(
                                &mut job,
                                ui.style(),
                                egui::FontSelection::Default,
                                egui::Align::Center,
                            );
                        }
                        let response = ui
                            .add(
                                egui::Label::new(job)
                                    .selectable(false)
                                    .truncate()
                                    .show_tooltip_when_elided(false)
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!("{}\n\n{}", s.message, tr().stash_tooltip()));
                        if response.clicked() {
                            stash_action = Some((s.index, s.target, StashAction::Show(s.target)));
                        }
                        response.context_menu(|ui| {
                            for (text, help, action) in [
                                (tr().stash_show(), None, StashAction::Show(s.target)),
                                (
                                    tr().stash_apply(),
                                    Some(tr().help_stash_apply()),
                                    StashAction::Apply,
                                ),
                                (tr().stash_pop(), Some(tr().help_stash_pop()), StashAction::Pop),
                                (tr().repo_delete(), None, StashAction::Drop(s.message.clone())),
                            ] {
                                let enabled = !busy || matches!(action, StashAction::Show(_));
                                let button = ui.add_enabled(enabled, egui::Button::new(text));
                                let button = match help {
                                    Some(h) => button.on_hover_text(h),
                                    None => button,
                                }
                                .on_disabled_hover_text(tr().wc_busy());
                                if button.clicked() {
                                    stash_action = Some((s.index, s.target, action));
                                    ui.close();
                                }
                            }
                        });
                    }
                });

            if !info.submodules.is_empty() {
                submodule_section(ui, theme, info, &open.handle, busy, &mut sub_action);
            }
        });
        match sub_action {
            Some(SubAction::Open(path)) => self.open_request = Some(path),
            Some(SubAction::Update(paths)) => {
                open.working
                    .submit(tr().sub_update_label(), false, &ui.ctx().clone(), move |b, r| {
                        b.submodule_update(r, &paths)
                    });
            }
            None => {}
        }
        if remote_dialog.is_some() {
            open.remote_dialog = remote_dialog;
        }
        if let Some(action) = remote_action {
            let ctx = ui.ctx().clone();
            match action {
                RemoteAction::Fetch(name) => open.fetch_remote(name, &ctx),
                RemoteAction::Remove(name) => open.confirm = Some(RepoConfirm::RemoveRemote(name)),
            }
        }
        if let Some(action) = history_action {
            open.handle_history_action(action, &ui.ctx().clone());
        }
        if let Some(action) = tag_action {
            let ctx = ui.ctx().clone();
            match action {
                TagAction::Reveal(id) => {
                    open.stash_shown = None;
                    open.mode = Mode::History;
                    open.history.reveal(id);
                }
                // Il checkout di un tag lascia HEAD staccato: stessa gestione degli errori dei branch.
                TagAction::Checkout(name) => {
                    let kind = CheckoutKind::Tag;
                    submit_checkout(&mut open.working, &open.checkout_slot, name, kind, &ctx);
                }
                TagAction::Push(name) => {
                    if let Some(remote) = preferred_remote(open.info.as_ref()) {
                        let timeout = harmonia_workspace::ops::network_timeout();
                        open.working
                            .submit_msg(tr().tag_push_label(&name), true, &ctx, move |b, r| {
                                b.push_tag(r, &remote, &name, timeout, &Default::default(), &mut |_| {})?;
                                Ok(format!("{} → {remote}", tr().out_published()))
                            });
                    }
                }
            }
        }
        if new_stash {
            open.open_stash_dialog();
        }
        if let Some((index, id, action)) = stash_action {
            open.stash_action(index, id, action, &ui.ctx().clone());
        }
    }
}

/// Azioni sui remote raccolte durante il disegno della barra laterale.
enum RemoteAction {
    Fetch(String),
    Remove(String),
}

fn remote_dialog_ui(open: &mut OpenRepo, ctx: &egui::Context) {
    let Some(dialog) = &mut open.remote_dialog else {
        return;
    };
    let existing: Vec<String> = open
        .info
        .as_ref()
        .map(|i| i.refs.remotes.iter().map(|r| r.name.clone()).collect())
        .unwrap_or_default();
    let mut close = false;
    let mut submit: Option<RemoteDialog> = None;
    let warning = harmonia_theme::current(ctx).ui.warning;
    let modal = egui::Modal::new(egui::Id::unique("remote-dialog")).show(ctx, |ui| {
        ui.set_width(460.0);
        let name_problem = |name: &str, current: Option<&str>| -> Option<&'static str> {
            let n = name.trim();
            if n.is_empty() {
                None
            } else if !valid_remote_name(n) {
                Some(tr().remote_invalid_name())
            } else if Some(n) != current && existing.iter().any(|e| e == n) {
                Some(tr().remote_exists())
            } else {
                None
            }
        };
        match dialog {
            RemoteDialog::Add { name, url, fetch } => {
                ui.heading(tr().remote_add_title());
                ui.label(tr().remote_name());
                let name_edit = ui
                    .add(
                        egui::TextEdit::singleline(name)
                            .hint_text("upstream")
                            .desired_width(440.0),
                    )
                    .text_menu();
                let problem = name_problem(name, None);
                if let Some(p) = problem {
                    ui.label(RichText::new(p).small().color(warning));
                }
                ui.label(tr().remote_url());
                let url_edit = ui
                    .add(
                        egui::TextEdit::singleline(url)
                            .hint_text(tr().remote_url_hint())
                            .desired_width(440.0),
                    )
                    .text_menu();
                // Al primo frame vince l'ultima richiesta: l'URL se il nome è già proposto ("origin").
                let (first, last) = if name.is_empty() {
                    (&url_edit, &name_edit)
                } else {
                    (&name_edit, &url_edit)
                };
                focus_on_open(first);
                focus_on_open(last);
                ui.checkbox(fetch, tr().remote_fetch_after());
                let ok = problem.is_none() && !name.trim().is_empty() && !url.trim().is_empty();
                let enter = submitted(&name_edit) || submitted(&url_edit);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(tr().create())).clicked() || (ok && enter) {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            RemoteDialog::Rename { old, new } => {
                ui.heading(tr().remote_rename_title(old));
                let edit = ui
                    .add(egui::TextEdit::singleline(new).desired_width(440.0))
                    .text_menu();
                focus_on_open(&edit);
                let problem = name_problem(new, Some(old.as_str()));
                if let Some(p) = problem {
                    ui.label(RichText::new(p).small().color(warning));
                }
                let ok = problem.is_none() && !new.trim().is_empty() && new.trim() != old.as_str();
                let enter = submitted(&edit);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(tr().rename())).clicked() || (ok && enter) {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            RemoteDialog::SetUrl {
                name, url, push_url, ..
            } => {
                ui.heading(tr().remote_url_title(name));
                ui.label(tr().remote_url());
                let url_edit = ui
                    .add(egui::TextEdit::singleline(url).desired_width(440.0))
                    .text_menu();
                focus_on_open(&url_edit);
                ui.label(tr().remote_push_url());
                let push_edit = ui
                    .add(
                        egui::TextEdit::singleline(push_url)
                            .hint_text(tr().remote_push_url_hint())
                            .desired_width(440.0),
                    )
                    .text_menu();
                let ok = !url.trim().is_empty();
                let enter = submitted(&url_edit) || submitted(&push_edit);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(ok, egui::Button::new(tr().remote_save()))
                        .clicked()
                        || (ok && enter)
                    {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
        }
    });
    // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
    if modal.should_close() && !dialog.dirty(open.info.as_ref()) {
        close = true;
    }
    if close {
        open.remote_dialog = None;
    }
    let Some(action) = submit else { return };
    match action {
        RemoteDialog::Add { name, url, fetch } => {
            let (name, url) = (name.trim().to_owned(), url.trim().to_owned());
            let timeout = harmonia_workspace::ops::network_timeout();
            open.working
                .submit_msg(tr().remote_add_label(&name), true, ctx, move |b, r| {
                    b.add_remote(r, &name, &url)?;
                    if !fetch {
                        return Ok(tr().wc_done().to_owned());
                    }
                    let summary = b.fetch_remote(r, &name, timeout, &Default::default(), &mut |_| {})?;
                    Ok(tr().remote_added_fetched(harmonia_workspace::ops::describe_fetch(&summary)))
                });
        }
        RemoteDialog::Rename { old, new } => {
            let new = new.trim().to_owned();
            open.working
                .submit(tr().remote_rename_title(&old), true, ctx, move |b, r| {
                    b.rename_remote(r, &old, &new)
                });
        }
        RemoteDialog::SetUrl {
            name,
            url,
            push_url,
            had_push_url,
        } => {
            let (url, push_url) = (url.trim().to_owned(), push_url.trim().to_owned());
            open.working
                .submit(tr().remote_url_title(&name), true, ctx, move |b, r| {
                    b.set_remote_url(r, &name, &url, false)?;
                    if !push_url.is_empty() {
                        b.set_remote_url(r, &name, &push_url, true)
                    } else if had_push_url {
                        // URL di push tolto: torna a valere quello di fetch.
                        let key = format!("remote.{name}.pushurl");
                        b.config_set(Some(r), harmonia_git::ConfigScope::Local, &key, "")
                    } else {
                        Ok(())
                    }
                });
        }
    }
}

impl OpenRepo {
    /// I riferimenti sono cambiati: si rilegge tutto ciò che ne dipende (file e confronto quando sono in vista).
    fn reload_refs(&mut self, ctx: &egui::Context) {
        self.history.reload(ctx);
        if let Some(reflog) = &mut self.reflog {
            reflog.reload(ctx);
        }
        if let Some(file) = &mut self.file {
            file.reload();
        }
        if let Some(compare) = &mut self.compare {
            compare.reload();
        }
    }

    /// Fetch di un solo remote, come scrittura esclusiva sul repo (l'esito compare nella barra di stato).
    fn fetch_remote(&mut self, name: String, ctx: &egui::Context) {
        let timeout = harmonia_workspace::ops::network_timeout();
        self.working
            .submit_msg(tr().remote_fetch_label(&name), true, ctx, move |b, r| {
                b.fetch_remote(r, &name, timeout, &Default::default(), &mut |_| {})
                    .map(|s| harmonia_workspace::ops::describe_fetch(&s))
            });
    }
}

/// Vista iniziale: History, oppure Working copy con `HARMONIA_START_VIEW=working-copy` (sviluppo e verifiche).
fn start_mode() -> Mode {
    match std::env::var("HARMONIA_START_VIEW").as_deref() {
        Ok("working-copy") => Mode::WorkingCopy,
        _ => Mode::History,
    }
}

/// Messaggio nella status bar: la prima riga, accorciata (un errore di git può essere lungo e non deve spingere fuori
/// il resto della barra); per intero al passaggio del mouse.
fn status_message(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    let first = text.lines().next().unwrap_or(text);
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() * 0.6).max(80.0));
        ui.add(
            egui::Label::new(RichText::new(first).color(color).small())
                .truncate()
                .show_tooltip_when_elided(false),
        )
        .on_hover_text(text);
    });
}

/// Perché adesso non si può creare uno stash; `None` se si può.
fn stash_blocked(status: &RepoStatus) -> Option<&'static str> {
    if status.conflicts() > 0 {
        Some(tr().stash_conflicts())
    } else if !status.is_dirty() {
        Some(tr().stash_nothing())
    } else {
        None
    }
}

/// Perché un comando è disabilitato: un'altra scrittura in corso, altrimenti `reason`.
pub(crate) fn why_disabled(busy: bool, reason: &'static str) -> &'static str {
    if busy { tr().wc_busy() } else { reason }
}

/// Nome di branch o tag accettabile per git (`git check-ref-format`, regole principali).
pub(crate) fn valid_branch_name(name: &str) -> bool {
    let n = name.trim();
    !matches!(n, "" | "@" | "HEAD")
        && !n.starts_with('-')
        && !n.ends_with('.')
        && !n.contains("..")
        && !n.contains("@{")
        // Ogni parte tra le `/`: non vuota, senza punto iniziale né `.lock` finale.
        && n.split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
        && !n
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
}

/// Checkout di un branch o di un tag in background.
/// Se git rifiuta, l'errore finisce in `slot` e la vista apre la finestra con la proposta di stash.
fn submit_checkout(
    working: &mut WorkingCopyView,
    slot: &CheckoutSlot,
    name: String,
    kind: CheckoutKind,
    ctx: &egui::Context,
) {
    let label = tr().repo_checkout_of(&name);
    let slot = Arc::clone(slot);
    working.submit(label, true, ctx, move |b, r| {
        kind.run(b, r, &name).inspect_err(|e| {
            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(CheckoutFailure {
                branch: name.clone(),
                kind: kind.clone(),
                error: e.to_string(),
            });
        })
    });
}

fn branch_dialog(open: &mut OpenRepo, ctx: &egui::Context) {
    let remote_name = preferred_remote(open.info.as_ref());
    let Some(dialog) = &mut open.branch_dialog else {
        return;
    };
    let local_exists = |name: &str| {
        open.info
            .as_ref()
            .is_some_and(|i| i.refs.local.iter().any(|b| b.name == name))
    };
    let tag_exists = |name: &str| {
        open.info
            .as_ref()
            .is_some_and(|i| i.refs.tags.iter().any(|t| t.name == name))
    };
    // Senza commit git può solo passare al nuovo branch (`switch -c`): crearlo senza passarci fallisce.
    let unborn = open
        .info
        .as_ref()
        .is_some_and(|i| matches!(i.status.head, Head::Unborn { .. }));
    let mut close = false;
    let mut submit: Option<BranchDialog> = None;
    let warning = harmonia_theme::current(ctx).ui.warning;
    let modal = egui::Modal::new(egui::Id::unique("branch-dialog")).show(ctx, |ui| {
        ui.set_width(420.0);
        match dialog {
            BranchDialog::New {
                name,
                start,
                checkout,
            } => {
                ui.heading(tr().branch_new());
                ui.label(tr().branch_from(start.as_deref().map_or("HEAD", crate::compare_view::short)));
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(name)
                            .hint_text("feature/JIRA-123")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                let must_switch = unborn && start.is_none();
                *checkout |= must_switch;
                ui.add_enabled(!must_switch, egui::Checkbox::new(checkout, tr().branch_switch()));
                let ok = name_feedback(ui, name, None, &local_exists, warning);
                let enter = submitted(&edit);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(tr().create())).clicked() || (ok && enter) {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::TrackRemote { remote_branch, name } => {
                ui.heading(tr().remote_checkout_title(remote_branch));
                ui.label(tr().remote_checkout_local_name());
                let edit = ui
                    .add(egui::TextEdit::singleline(name).desired_width(400.0))
                    .text_menu();
                focus_on_open(&edit);
                let n = name.trim();
                let exists = local_exists(n);
                let ok = valid_branch_name(n) && !exists;
                if !n.is_empty() && !valid_branch_name(n) {
                    ui.label(RichText::new(tr().branch_invalid_name()).small().color(warning));
                } else if exists {
                    ui.label(
                        RichText::new(tr().remote_checkout_exists())
                            .small()
                            .color(warning),
                    );
                }
                let enter = submitted(&edit);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new("Checkout")).clicked() || (ok && enter) {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::Rename { old, new } => {
                ui.heading(tr().branch_rename_title(old));
                let edit = ui
                    .add(egui::TextEdit::singleline(new).desired_width(400.0))
                    .text_menu();
                focus_on_open(&edit);
                let ok = name_feedback(ui, new, Some(old.as_str()), &local_exists, warning)
                    && new.trim() != old.as_str();
                let enter = submitted(&edit);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(tr().rename())).clicked() || (ok && enter) {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::Tag {
                name,
                message,
                push,
                target,
            } => {
                ui.heading(tr().tag_title());
                let from = target.as_deref().map_or("HEAD", crate::compare_view::short);
                ui.label(tr().branch_from(from));
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(name)
                            .hint_text("v1.4.0")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                ui.add(
                    egui::TextEdit::multiline(message)
                        .hint_text(tr().tag_message())
                        .desired_rows(2)
                        .desired_width(400.0),
                )
                .text_menu()
                .on_hover_text(tr().help_tag_annotated());
                if remote_name.is_some() {
                    ui.checkbox(push, tr().tag_push());
                } else {
                    *push = false;
                }
                let n = name.trim();
                let valid = valid_branch_name(n);
                let exists = tag_exists(n);
                if !n.is_empty() && !valid {
                    ui.label(RichText::new(tr().branch_invalid_name()).small().color(warning));
                } else if exists {
                    ui.label(RichText::new(tr().tag_exists()).small().color(warning));
                }
                let ok = valid && !exists;
                // Invio solo dal nome: nel messaggio (più righe) va a capo.
                let enter = submitted(&edit);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok, egui::Button::new(tr().create())).clicked() || (ok && enter) {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::DeleteTag { name, remote } => {
                ui.heading(tr().tag_delete_title(name));
                ui.label(tr().tag_delete_note());
                match &remote_name {
                    Some(r) => {
                        ui.checkbox(remote, tr().tag_delete_on_remote(r));
                    }
                    None => *remote = false,
                }
                if *remote {
                    ui.label(RichText::new(tr().tag_delete_remote_warning()).color(warning));
                }
                ui.horizontal(|ui| {
                    if ui.button(tr().delete()).clicked() {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
            BranchDialog::Delete { name, force } => {
                ui.heading(tr().branch_delete_title(name));
                ui.label(tr().branch_delete_note());
                ui.checkbox(force, tr().branch_force_delete())
                    .on_hover_text(tr().help_force_delete());
                if *force {
                    ui.label(RichText::new(tr().branch_force_delete_warning()).color(warning));
                }
                ui.horizontal(|ui| {
                    if ui.button(tr().delete()).clicked() {
                        submit = Some(dialog.clone());
                        close = true;
                    }
                    if ui.button(tr().cancel()).clicked() {
                        close = true;
                    }
                });
            }
        }
    });
    // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
    if modal.should_close() && !dialog.dirty() {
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
                .submit(tr().branch_new_label(&name), true, ctx, move |b, r| {
                    b.create_branch(r, &name, start.as_deref(), checkout)
                });
        }
        BranchDialog::TrackRemote { remote_branch, name } => {
            let name = name.trim().to_owned();
            let slot = Arc::clone(&open.checkout_slot);
            open.working
                .submit(tr().repo_checkout_of(&remote_branch), true, ctx, move |b, r| {
                    b.checkout_remote_branch(r, &remote_branch, &name)
                        .inspect_err(|e| {
                            *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                                Some(CheckoutFailure {
                                    branch: remote_branch.clone(),
                                    kind: CheckoutKind::Track(name.clone()),
                                    error: e.to_string(),
                                });
                        })
                });
        }
        BranchDialog::Rename { old, new } => {
            let new = new.trim().to_owned();
            open.working
                .submit(tr().branch_rename_title(&old), true, ctx, move |b, r| {
                    b.rename_branch(r, &old, &new)
                });
        }
        BranchDialog::Delete { name, force } => {
            open.working
                .submit(tr().branch_delete_title(&name), true, ctx, move |b, r| {
                    b.delete_branch(r, &name, force)
                });
        }
        BranchDialog::DeleteTag { name, remote } => {
            let remote = remote_name.filter(|_| remote);
            let timeout = harmonia_workspace::ops::network_timeout();
            open.working
                .submit_msg(tr().tag_delete_title(&name), true, ctx, move |b, r| {
                    b.delete_tag(r, &name)?;
                    match remote {
                        Some(remote) => {
                            b.delete_remote_tag(r, &remote, &name, timeout, &Default::default(), &mut |_| {})
                                .map_err(|e| {
                                    harmonia_git::GitError::Command(tr().out_tag_remote_delete_failed(e))
                                })?;
                            Ok(tr().out_tag_deleted_remote(&remote))
                        }
                        None => Ok(tr().out_deleted().to_owned()),
                    }
                });
        }
        BranchDialog::Tag {
            name,
            message,
            push,
            target,
        } => {
            let name = name.trim().to_owned();
            let message = (!message.trim().is_empty()).then(|| message.trim().to_owned());
            let remote = remote_name.filter(|_| push);
            let timeout = harmonia_workspace::ops::network_timeout();
            open.working
                .submit_msg(tr().tag_label(&name), true, ctx, move |b, r| {
                    b.create_tag(r, &name, message.as_deref(), target.as_deref())?;
                    match remote {
                        Some(remote) => {
                            b.push_tag(r, &remote, &name, timeout, &Default::default(), &mut |_| {})?;
                            Ok(tr().out_tag_pushed(&remote))
                        }
                        None => Ok(tr().out_created().to_owned()),
                    }
                });
        }
    }
}

/// Controlla il nome di un nuovo branch (o rinominato da `current`), mostra il problema sotto il campo e dice se
/// il nome si può usare.
fn name_feedback(
    ui: &mut egui::Ui,
    name: &str,
    current: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
    warning: egui::Color32,
) -> bool {
    let n = name.trim();
    if n.is_empty() {
        return false;
    }
    if !valid_branch_name(n) {
        ui.label(RichText::new(tr().branch_invalid_name()).small().color(warning));
        return false;
    }
    if Some(n) != current && exists(n) {
        ui.label(RichText::new(tr().branch_exists()).small().color(warning));
        return false;
    }
    true
}

/// Mostra `items` come albero diviso sugli `/` del nome (`feature/deploy` → `feature` › `deploy`). `items` deve
/// essere ordinato per nome: i nomi con lo stesso prefisso sono così contigui e i gruppi si trovano senza allocare.
#[allow(clippy::too_many_arguments)]
fn ref_tree<T>(
    ui: &mut egui::Ui,
    items: &[T],
    name: &impl Fn(&T) -> &str,
    prefix: usize,
    salt: egui::Id,
    color: egui::Color32,
    open: &impl Fn(&[T]) -> bool,
    leaf: &mut impl FnMut(&mut egui::Ui, &T, &str),
) {
    let mut i = 0;
    while i < items.len() {
        let rest = &name(&items[i])[prefix..];
        let Some((folder, _)) = rest.split_once('/') else {
            leaf(ui, &items[i], rest);
            i += 1;
            continue;
        };
        let inner = prefix + folder.len() + 1;
        let end = i + items[i..]
            .iter()
            .take_while(|t| {
                let n = name(t);
                n.len() > inner && n[prefix..].starts_with(folder) && n.as_bytes()[inner - 1] == b'/'
            })
            .count();
        let group = &items[i..end];
        let path = &name(&items[i])[..inner];
        tree_node(
            ui,
            salt.with(path),
            open(group),
            RichText::new(folder).color(color),
            |_| {},
            |ui| ref_tree(ui, group, name, inner, salt, color, open, leaf),
        );
        i = end;
    }
}

/// Nodo richiudibile di un albero della barra laterale (remote, cartella di branch o tag): triangolo e nome
/// cliccabile, alto quanto il testo, come le foglie. `header` riceve la risposta del nome (tooltip, menu).
fn tree_node(
    ui: &mut egui::Ui,
    id: egui::Id,
    default_open: bool,
    text: RichText,
    header: impl FnOnce(egui::Response),
    body: impl FnOnce(&mut egui::Ui),
) {
    // La riga dell'intestazione è un `horizontal`, alto almeno `interact_size.y`: la si porta all'altezza del
    // testo, così sopra il nome non resta più spazio che sopra una foglia. Il corpo torna alla misura normale.
    let normal = ui.spacing().interact_size.y;
    let row = ui.text_style_height(&egui::TextStyle::Body);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = row;
        let mut clicked = false;
        let mut node =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, default_open)
                .show_header(ui, |ui| {
                    let response = ui
                        .add(
                            egui::Label::new(text)
                                .selectable(false)
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    clicked = response.clicked();
                    header(response);
                });
        if clicked {
            node.toggle();
        }
        node.body(|ui| {
            ui.spacing_mut().interact_size.y = normal;
            body(ui);
        });
    });
}

/// Sezione SUBMODULES della barra laterale: stato di ciascuno, clic per aprirlo, menu per aggiornarlo.
fn submodule_section(
    ui: &mut egui::Ui,
    theme: &Theme,
    info: &RepoInfo,
    handle: &RepoHandle,
    busy: bool,
    action: &mut Option<SubAction>,
) {
    let muted = theme.ui.text_muted;
    let short = |id: Option<harmonia_core::Oid>| id.map_or_else(|| "—".to_owned(), |id| id.short(8));
    section(ui, "sec-submodules", true)
        .show_header(ui, |ui| {
            ui.label(section_title(
                ui.style(),
                crate::icons::Icon::Workspace,
                tr().sec_submodules(),
                info.submodules.len(),
                theme,
            ))
            .on_hover_text(tr().help_submodule());
            let behind = info
                .submodules
                .iter()
                .any(|s| s.state() != SubmoduleState::UpToDate);
            if ui
                .add_enabled(
                    !busy && behind,
                    egui::Button::new(crate::icons::Icon::Refresh.rich()).small(),
                )
                .on_hover_text(format!("{}\n\n{}", tr().sub_update_all(), tr().help_sub_update()))
                .on_disabled_hover_text(why_disabled(busy, tr().sub_all_up_to_date()))
                .clicked()
            {
                *action = Some(SubAction::Update(Vec::new()));
            }
        })
        .body(|ui| {
            for s in &info.submodules {
                let state = s.state();
                let (note, color) = match state {
                    SubmoduleState::UpToDate => (None, theme.ui.text),
                    SubmoduleState::Changed => (Some(tr().sub_changed()), theme.status.dirty),
                    SubmoduleState::NotInitialized => (Some(tr().sub_not_initialized()), muted),
                };
                let mut job = egui::text::LayoutJob::default();
                RichText::new(s.path.display()).color(color).append_to(
                    &mut job,
                    ui.style(),
                    egui::FontSelection::Default,
                    egui::Align::Center,
                );
                if let Some(note) = note {
                    RichText::new(format!("  {note}")).small().color(color).append_to(
                        &mut job,
                        ui.style(),
                        egui::FontSelection::Default,
                        egui::Align::Center,
                    );
                }
                let dir = handle
                    .work_dir
                    .as_ref()
                    .map(|w| w.join(s.path.display().as_ref()));
                let can_open = state != SubmoduleState::NotInitialized && dir.is_some();
                let response = ui
                    .add(
                        egui::Label::new(job)
                            .selectable(false)
                            .truncate()
                            .show_tooltip_when_elided(false)
                            .sense(egui::Sense::click()),
                    )
                    .on_hover_text(format!(
                        "{}\n{}",
                        s.path.display(),
                        tr().sub_tooltip(
                            s.url.as_deref().unwrap_or("—"),
                            &short(s.recorded),
                            &short(s.checked_out),
                        )
                    ));
                let response = if can_open {
                    response.on_hover_cursor(egui::CursorIcon::PointingHand)
                } else {
                    response
                };
                if can_open && response.clicked() {
                    *action = dir.clone().map(SubAction::Open);
                }
                response.context_menu(|ui| {
                    if ui
                        .add_enabled(can_open, egui::Button::new(tr().sub_open()))
                        .on_disabled_hover_text(tr().sub_open_missing())
                        .clicked()
                    {
                        *action = dir.clone().map(SubAction::Open);
                        ui.close();
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().sub_update()))
                        .on_hover_text(tr().help_sub_update())
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        *action = Some(SubAction::Update(vec![s.path.clone()]));
                        ui.close();
                    }
                    if ui.button(tr().sub_copy_path()).clicked() {
                        ui.ctx().copy_text(s.path.display().into_owned());
                        ui.close();
                    }
                });
            }
        });
}

/// Sezione della barra laterale che si chiude col triangolo accanto al titolo; aperta o chiusa resta così (per
/// repo, nella memoria di egui: chi disegna la barra ne sala l'id con il percorso).
fn section(ui: &egui::Ui, id: &str, default_open: bool) -> egui::collapsing_header::CollapsingState {
    egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(id),
        default_open,
    )
}

fn section_title(
    style: &egui::Style,
    icon: crate::icons::Icon,
    name: &str,
    count: usize,
    theme: &Theme,
) -> egui::text::LayoutJob {
    crate::icons::text(
        style,
        icon,
        RichText::new(format!("{name}  {count}"))
            .small()
            .strong()
            .color(theme.ui.text_muted),
    )
}

pub(crate) fn count_text(n: u32) -> String {
    if n >= DIVERGENCE_CAP {
        format!("{n}+")
    } else {
        n.to_string()
    }
}

/// Testi e colori degli indicatori ↑ avanti / ↓ indietro (solo quelli diversi da zero).
fn divergence_parts(
    d: Divergence,
    theme: &Theme,
) -> impl Iterator<Item = (crate::icons::Icon, String, egui::Color32)> {
    let ahead = (d.ahead > 0).then(|| (crate::icons::Icon::Ahead, count_text(d.ahead), theme.status.ahead));
    let behind = (d.behind > 0).then(|| {
        (
            crate::icons::Icon::Behind,
            count_text(d.behind),
            theme.status.behind,
        )
    });
    ahead.into_iter().chain(behind)
}

fn divergence_labels(ui: &mut egui::Ui, theme: &Theme, d: Divergence, small: bool) {
    for (icon, text, color) in divergence_parts(d, theme) {
        let t = RichText::new(text)
            .family(egui::FontFamily::Monospace)
            .color(color);
        // `.small()` riporterebbe il testo al font proporzionale: si riduce solo la dimensione.
        let t = if small {
            t.size(theme.typography.size * 0.8)
        } else {
            t
        };
        ui.label(crate::icons::text(ui.style(), icon, t))
            .on_hover_text(tr().help_divergence());
    }
}

pub(crate) fn in_progress_label(op: InProgress) -> &'static str {
    match op {
        InProgress::Merge => "merge",
        InProgress::Rebase => "rebase",
        InProgress::CherryPick => "cherry-pick",
        InProgress::Revert => "revert",
        InProgress::Bisect => "bisect",
        InProgress::ApplyMailbox => "am",
    }
}

/// Conferme per le operazioni rischiose della vista del repo.
#[derive(Debug, Clone)]
enum RepoConfirm {
    /// Annulla merge/rebase/cherry-pick/revert in corso.
    Abort(InProgress),
    /// Rebase del branch corrente su un branch o commit.
    Rebase(String),
    DropStash {
        index: usize,
        /// Stash atteso in `stash@{index}`: se nel frattempo la lista è cambiata non si elimina niente.
        id: harmonia_core::Oid,
        message: String,
    },
    RemoveRemote(String),
    /// Annulla l'ultima operazione sul branch corrente.
    Undo(UndoPlan),
    /// Avvia un bisect: il commit è buono, HEAD cattivo.
    BisectStart(harmonia_core::Oid),
    /// Solo un messaggio (operazione non possibile adesso).
    Notice(String),
}

/// Cosa fa "Annulla ultima operazione": riporta il branch dov'era prima dell'ultima voce del suo reflog.
#[derive(Debug, Clone)]
struct UndoPlan {
    branch: String,
    /// Ultima voce del reflog del branch (`commit: Fix lint`, `rebase (finish): …`).
    description: String,
    /// La voce da annullare: alla conferma deve essere ancora l'ultima.
    entry: harmonia_core::repo::ReflogEntry,
    target: harmonia_core::Oid,
    mode: ResetMode,
}

/// Finestra "Stash": messaggio, non tracciati, scelta dei file.
#[derive(Debug, Clone)]
struct StashDialog {
    message: String,
    include_untracked: bool,
    /// (file, scelto, non tracciato): i non tracciati contano solo con `include_untracked`.
    files: Vec<(GitPath, bool, bool)>,
}

impl StashDialog {
    /// File che lo stash può prendere: i non tracciati solo se inclusi (`git stash push -- file` li rifiuta).
    fn eligible(&self) -> impl Iterator<Item = &(GitPath, bool, bool)> {
        let untracked = self.include_untracked;
        self.files.iter().filter(move |(_, _, u)| untracked || !u)
    }
}

/// Nome proposto per la patch di un commit, come `git format-patch`: `abc12345-oggetto-del-commit.patch`.
fn patch_file_name(id: &harmonia_core::Oid, summary: &str) -> String {
    let mut slug = String::new();
    for c in summary.chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 52 {
            break;
        }
    }
    // Un oggetto senza lettere né cifre (solo simboli) non lascia niente da aggiungere.
    match slug.trim_matches('-') {
        "" => format!("{}.patch", id.short(8)),
        slug => format!("{}-{slug}.patch", id.short(8)),
    }
}

/// Salva il passo del bisect per il banner e lo descrive per il messaggio di esito.
fn bisect_text(b: &dyn GitBackend, r: &RepoHandle, slot: &BisectSlot, step: BisectStep) -> String {
    let head = b.head(r).ok();
    *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((step, head));
    match step {
        BisectStep::Testing {
            commit,
            remaining,
            steps,
        } => tr().bisect_testing(&commit.short(8), remaining, steps),
        BisectStep::Found(id) => tr().bisect_found(&id.short(8)),
    }
}

fn integration_text(result: Integration) -> String {
    match result {
        Integration::Done => tr().integration_done().into(),
        Integration::Conflicts => tr().integration_conflicts().into(),
    }
}

impl OpenRepo {
    fn handle_history_action(&mut self, action: HistoryAction, ctx: &egui::Context) {
        match action {
            HistoryAction::CherryPick(id) => {
                self.working.submit_msg("Cherry-pick", true, ctx, move |b, r| {
                    b.cherry_pick(r, &id).map(integration_text)
                })
            }
            HistoryAction::Revert(id) => {
                self.working.submit_msg("Revert", true, ctx, move |b, r| {
                    b.revert(r, &id).map(integration_text)
                });
            }
            HistoryAction::Merge(target) => {
                let label = tr().merge_of(crate::compare_view::short(&target));
                self.working.submit_msg(label, true, ctx, move |b, r| {
                    b.merge(r, &target, false).map(integration_text)
                });
            }
            HistoryAction::Rebase(target) => self.confirm = Some(RepoConfirm::Rebase(target)),
            HistoryAction::Reset(id) => self.reset_request = Some(id),
            HistoryAction::InteractiveRebase(id) => self.rebase_request = Some(id),
            HistoryAction::NewBranch(start) => {
                self.branch_dialog = Some(BranchDialog::New {
                    name: String::new(),
                    start: Some(start),
                    checkout: true,
                });
            }
            HistoryAction::NewTag(target) => {
                self.branch_dialog = Some(BranchDialog::Tag {
                    name: String::new(),
                    message: String::new(),
                    push: true,
                    target: Some(target),
                });
            }
            HistoryAction::DeleteTag(name) => {
                self.branch_dialog = Some(BranchDialog::DeleteTag { name, remote: false });
            }
            HistoryAction::CopySha(id) => ctx.copy_text(id.to_string()),
            HistoryAction::SavePatch(id, summary) => self.save_patch(id, &summary, ctx),
            HistoryAction::CopyPatch(id) => {
                let ctx2 = ctx.clone();
                self.working.submit_msg("Patch", false, ctx, move |b, r| {
                    ctx2.copy_text(b.format_patch(r, &id)?);
                    Ok(tr().patch_copied().to_owned())
                });
            }
            HistoryAction::BisectStart(id) => {
                let dirty = self.info.as_ref().is_some_and(|i| i.status.is_dirty());
                self.confirm = Some(if dirty {
                    RepoConfirm::Notice(tr().bisect_dirty().into())
                } else {
                    RepoConfirm::BisectStart(id)
                });
            }
            HistoryAction::BisectMark(mark, id) => self.bisect_mark(mark, Some(id), ctx),
            HistoryAction::Compare { base, target } => {
                self.compare_request = Some((base, target));
                ctx.request_repaint();
            }
        }
    }

    /// Barra mostrata durante un merge/rebase/cherry-pick/revert in corso.
    fn in_progress_banner(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(info) = &self.info else { return };
        let Some(op) = info.status.in_progress else { return };
        if op == InProgress::Bisect {
            self.bisect_banner(ui, theme);
            return;
        }
        let conflicts = info.status.conflicts();
        let busy = self.working.is_busy();
        let ctx = ui.ctx().clone();
        let mut action: Option<Sequence> = None;
        egui::Frame::new()
            .fill(theme.ui.code_bg)
            .stroke(Stroke::new(
                1.0,
                if conflicts > 0 {
                    theme.status.conflict
                } else {
                    theme.status.ok
                },
            ))
            .corner_radius(theme.shape.radius)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                crate::layout::wrapped(ui, |ui| {
                    ui.label(crate::icons::text(
                        ui.style(),
                        crate::icons::Icon::Merge,
                        RichText::new(tr().repo_in_progress(in_progress_label(op))).strong(),
                    ));
                    if conflicts > 0 {
                        ui.label(crate::icons::text(
                            ui.style(),
                            crate::icons::Icon::Conflict,
                            RichText::new(tr().n_conflicts_to_resolve(conflicts))
                                .color(theme.status.conflict),
                        ));
                        if self.mode != Mode::WorkingCopy && ui.button(tr().op_open_working_copy()).clicked()
                        {
                            self.mode = Mode::WorkingCopy;
                        }
                    } else {
                        ui.label(RichText::new(tr().op_no_conflicts()).color(theme.status.ok));
                    }
                    ui.separator();
                    if ui
                        .add_enabled(!busy && conflicts == 0, egui::Button::new(tr().op_continue()))
                        .on_hover_text(tr().help_continue())
                        .on_disabled_hover_text(why_disabled(busy, tr().wc_resolve_conflicts_first()))
                        .clicked()
                    {
                        action = Some(Sequence::Continue);
                    }
                    if matches!(
                        op,
                        InProgress::Rebase
                            | InProgress::CherryPick
                            | InProgress::Revert
                            | InProgress::ApplyMailbox
                    ) && ui
                        .add_enabled(!busy, egui::Button::new(tr().op_skip()))
                        .on_hover_text(tr().op_skip_hint())
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        action = Some(Sequence::Skip);
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().op_abort_menu()))
                        .on_hover_text(tr().help_abort())
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        self.confirm = Some(RepoConfirm::Abort(op));
                    }
                });
            });
        if let Some(a) = action {
            let label = match a {
                Sequence::Continue => tr().op_continue(),
                Sequence::Skip => tr().op_skip(),
                Sequence::Abort => tr().cancel(),
            };
            self.working.submit_msg(label, true, &ctx, move |b, r| {
                b.sequence(r, op, a).map(integration_text)
            });
        }
    }

    /// Checkout rifiutato: errore di git ben visibile e, se ci sono modifiche, "Stash e checkout".
    fn checkout_failed_dialog(&mut self, ctx: &egui::Context, theme: &Theme) {
        let Some(failure) = &self.checkout_failed else {
            return;
        };
        let has_changes = self.info.as_ref().is_some_and(|i| !i.status.files.is_empty());
        let busy = self.working.is_busy();
        let mut decision: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::unique("checkout-failed")).show(ctx, |ui| {
            ui.set_width(520.0);
            ui.heading(tr().checkout_failed_title(&failure.branch));
            ui.label(tr().checkout_refused());
            egui::Frame::new()
                .fill(theme.ui.code_bg)
                .corner_radius(theme.shape.radius)
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.label(
                            RichText::new(&failure.error)
                                .monospace()
                                .small()
                                .color(theme.ui.error),
                        );
                    });
                });
            if has_changes {
                ui.add_space(6.0);
                ui.label(tr().checkout_stash_hint());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if has_changes
                    && ui
                        .add_enabled(!busy, egui::Button::new(tr().checkout_stash_and_switch()))
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                {
                    decision = Some(true);
                }
                if ui.button(tr().back()).clicked() {
                    decision = Some(false);
                }
            });
        });
        if modal.should_close() && decision.is_none() {
            decision = Some(false);
        }
        let Some(go) = decision else { return };
        let Some(failure) = self.checkout_failed.take() else {
            return;
        };
        if !go {
            return;
        }
        let (branch, kind) = (failure.branch, failure.kind);
        let label = tr().repo_checkout_of(&branch);
        let message = tr().checkout_stash_message(&branch);
        self.working.submit_msg(label, true, ctx, move |b, r| {
            b.stash_push(r, Some(&message), &[], true)?;
            kind.run(b, r, &branch).map_err(|e| {
                harmonia_git::GitError::Command(tr().checkout_failed_after_stash(&e.to_string()))
            })?;
            Ok(tr().checkout_stash_done().to_owned())
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(confirm) = &self.confirm else { return };
        let busy = self.working.is_busy();
        let mut decision = None;
        let warning = harmonia_theme::current(ctx).ui.warning;
        let modal = egui::Modal::new(egui::Id::unique("repo-confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(tr().confirm());
            match confirm {
                RepoConfirm::Abort(InProgress::Bisect) => {
                    ui.label(tr().bisect_end_confirm());
                }
                RepoConfirm::Abort(op) => {
                    ui.label(tr().abort_confirm(in_progress_label(*op)));
                }
                RepoConfirm::BisectStart(id) => {
                    ui.label(tr().bisect_confirm(&id.short(8)));
                    ui.label(tr().bisect_confirm_note());
                }
                RepoConfirm::Rebase(target) => {
                    ui.label(tr().rebase_confirm(crate::compare_view::short(target)));
                    ui.label(RichText::new(tr().rebase_warning()).color(warning));
                }
                RepoConfirm::DropStash { message, .. } => {
                    ui.label(tr().stash_drop_confirm(&stash_title(message)));
                    ui.label(RichText::new(tr().stash_drop_warning()).color(warning));
                }
                RepoConfirm::RemoveRemote(name) => {
                    ui.label(tr().remote_remove_confirm(name));
                    ui.label(RichText::new(tr().remote_remove_warning()).color(warning));
                }
                RepoConfirm::Undo(plan) => {
                    ui.label(tr().undo_confirm(&plan.branch, &plan.description));
                    ui.label(tr().undo_target(&plan.target.short(8)));
                    ui.label(if plan.mode == ResetMode::Soft {
                        tr().undo_soft_note()
                    } else {
                        tr().undo_keep_note()
                    });
                }
                RepoConfirm::Notice(text) => {
                    ui.label(text.as_str());
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let go = match confirm {
                    RepoConfirm::Abort(InProgress::Bisect) => Some(tr().bisect_end()),
                    RepoConfirm::Abort(_) => Some(tr().op_abort()),
                    RepoConfirm::BisectStart(_) => Some(tr().bisect_run()),
                    RepoConfirm::Rebase(_) => Some("Rebase"),
                    RepoConfirm::DropStash { .. } | RepoConfirm::RemoveRemote(_) => Some(tr().delete()),
                    RepoConfirm::Undo(_) => Some(tr().undo_run()),
                    RepoConfirm::Notice(_) => None,
                };
                if let Some(go) = go
                    && ui
                        .add_enabled(!busy, egui::Button::new(go))
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                {
                    decision = Some(true);
                }
                if ui.button(tr().back()).clicked() {
                    decision = Some(false);
                }
            });
        });
        if modal.should_close() && decision.is_none() {
            decision = Some(false);
        }
        let Some(go) = decision else { return };
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        if !go {
            return;
        }
        if matches!(confirm, RepoConfirm::Abort(InProgress::Bisect)) {
            *self
                .bisect
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        match confirm {
            RepoConfirm::Abort(op) => {
                let label = if op == InProgress::Bisect {
                    tr().bisect_end()
                } else {
                    tr().op_abort()
                };
                self.working.submit_msg(label, true, ctx, move |b, r| {
                    b.sequence(r, op, Sequence::Abort).map(integration_text)
                });
            }
            RepoConfirm::Rebase(target) => {
                let label = tr().rebase_onto(crate::compare_view::short(&target));
                self.working.submit_msg(label, true, ctx, move |b, r| {
                    b.rebase(r, &target).map(integration_text)
                });
            }
            RepoConfirm::DropStash { index, id, message } => {
                self.stash_shown = None;
                self.working.submit(
                    tr().stash_drop_label(&stash_title(&message)),
                    true,
                    ctx,
                    move |b, r| {
                        check_stash(b, r, index, id)?;
                        b.stash_drop(r, index)
                    },
                );
            }
            RepoConfirm::RemoveRemote(name) => {
                self.working
                    .submit(tr().remote_remove_label(&name), true, ctx, move |b, r| {
                        b.remove_remote(r, &name)
                    });
            }
            RepoConfirm::Undo(plan) => {
                let target = plan.target.to_string();
                self.working
                    .submit_msg(tr().action_undo(), true, ctx, move |b, r| {
                        // Il piano può essere vecchio (commit o checkout fatti a finestra aperta): annullerebbe altro.
                        let status = b.status(r)?;
                        let last = b.reflog(r, &format!("refs/heads/{}", plan.branch), 1)?;
                        if status.head.branch_name() != Some(plan.branch.as_str())
                            || status.in_progress.is_some()
                            || last.first() != Some(&plan.entry)
                        {
                            return Err(harmonia_git::GitError::Command(tr().undo_moved().into()));
                        }
                        b.reset(r, &target, plan.mode)?;
                        Ok(tr().undo_done(&plan.description))
                    });
            }
            RepoConfirm::BisectStart(id) => {
                let slot = Arc::clone(&self.bisect);
                let good = id.to_string();
                self.working.submit_msg("Bisect", true, ctx, move |b, r| {
                    let step = b.bisect_start(r, "HEAD", &good)?;
                    Ok(bisect_text(b, r, &slot, step))
                });
            }
            RepoConfirm::Notice(_) => {}
        }
    }

    /// Dialogo nativo per le patch, aperto sulla cartella del repo (come «Sfoglia…» sui campi percorso).
    fn patch_dialog(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match &self.handle.work_dir {
            Some(dir) => dialog.set_directory(dir),
            None => dialog,
        }
    }

    /// Chiede dove salvare la patch del commit (dialogo nativo) e la scrive in background.
    fn save_patch(&mut self, id: harmonia_core::Oid, summary: &str, ctx: &egui::Context) {
        let Some(path) = self
            .patch_dialog()
            .set_file_name(patch_file_name(&id, summary))
            .add_filter(tr().patch_filter(), &["patch", "diff"])
            .save_file()
        else {
            return;
        };
        self.working.submit_msg("Patch", false, ctx, move |b, r| {
            let text = b.format_patch(r, &id)?;
            std::fs::write(&path, text).map_err(|e| harmonia_git::GitError::Command(e.to_string()))?;
            Ok(tr().patch_saved(&path.display().to_string()))
        });
    }

    /// Sceglie un file di patch (dialogo nativo) e lo applica.
    fn apply_patch(&mut self, ctx: &egui::Context) {
        let Some(path) = self
            .patch_dialog()
            .add_filter(tr().patch_filter(), &["patch", "diff", "eml", "mbox"])
            .pick_file()
        else {
            return;
        };
        self.working.submit_msg(
            tr().menu_apply_patch().trim_end_matches('…'),
            true,
            ctx,
            move |b, r| b.apply_patch_file(r, &path).map(integration_text),
        );
    }

    /// Giudica il commit in prova (o `commit`) e passa al successivo.
    fn bisect_mark(&mut self, mark: BisectMark, commit: Option<harmonia_core::Oid>, ctx: &egui::Context) {
        let slot = Arc::clone(&self.bisect);
        let label = match mark {
            BisectMark::Good => tr().bisect_good(),
            BisectMark::Bad => tr().bisect_bad(),
            BisectMark::Skip => tr().op_skip(),
        };
        self.working.submit_msg(label, true, ctx, move |b, r| {
            let commit = commit.map(|c| c.to_string());
            let step = b.bisect_mark(r, mark, commit.as_deref())?;
            Ok(bisect_text(b, r, &slot, step))
        });
    }

    /// Barra del bisect in corso: commit da provare (o trovato) e giudizio.
    fn bisect_banner(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let busy = self.working.is_busy();
        let head = self.info.as_ref().map(|i| &i.status.head);
        // Un passo che non corrisponde più a HEAD (bisect proseguito o riavviato da terminale) non si mostra.
        let step = self
            .bisect
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|(step, at)| match step {
                BisectStep::Testing { commit, .. } => head == Some(&Head::Detached(*commit)),
                BisectStep::Found(_) => at.is_none() || at.as_ref() == head,
            })
            .map(|(step, _)| *step);
        let ctx = ui.ctx().clone();
        let mut mark = None;
        egui::Frame::new()
            .fill(theme.ui.code_bg)
            .stroke(Stroke::new(1.0, theme.ui.accent))
            .corner_radius(theme.shape.radius)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                crate::layout::wrapped(ui, |ui| {
                    let text = match step {
                        Some(BisectStep::Testing {
                            commit,
                            remaining,
                            steps,
                        }) => tr().bisect_testing(&commit.short(8), remaining, steps),
                        Some(BisectStep::Found(id)) => tr().bisect_found(&id.short(8)),
                        None => tr().bisect_in_progress().to_owned(),
                    };
                    ui.label(crate::icons::text(
                        ui.style(),
                        crate::icons::Icon::Search,
                        RichText::new(text).strong(),
                    ));
                    ui.separator();
                    if let Some(BisectStep::Found(id)) = step {
                        if ui.button(tr().bisect_show()).clicked() {
                            self.history.reveal(id);
                            self.mode = Mode::History;
                        }
                    } else {
                        for (m, text, help) in [
                            (BisectMark::Good, tr().bisect_good(), tr().bisect_good_help()),
                            (BisectMark::Bad, tr().bisect_bad(), tr().bisect_bad_help()),
                            (BisectMark::Skip, tr().op_skip(), tr().bisect_skip_help()),
                        ] {
                            if ui
                                .add_enabled(!busy, egui::Button::new(text))
                                .on_hover_text(help)
                                .on_disabled_hover_text(tr().wc_busy())
                                .clicked()
                            {
                                mark = Some(m);
                            }
                        }
                    }
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().bisect_end_menu()))
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        self.confirm = Some(RepoConfirm::Abort(InProgress::Bisect));
                    }
                });
            });
        if let Some(m) = mark {
            self.bisect_mark(m, None, &ctx);
        }
    }

    fn upstream_ahead(&self) -> Option<u32> {
        self.info
            .as_ref()
            .and_then(|i| i.status.upstream.as_ref())
            .and_then(|u| u.divergence)
            .map(|d| d.ahead)
    }

    fn open_reset(&mut self, id: harmonia_core::Oid, backend: &Arc<dyn GitBackend>, ctx: &egui::Context) {
        let Some(info) = &self.info else {
            self.confirm = Some(RepoConfirm::Notice(tr().repo_reading_status().to_owned()));
            return;
        };
        if let Some(op) = info.status.in_progress {
            self.confirm = Some(RepoConfirm::Notice(
                tr().blocked_in_progress(in_progress_label(op)),
            ));
            return;
        }
        let branch = info.status.head.branch_name().map(str::to_owned);
        self.reset_dialog = Some(ResetDialog::new(
            id,
            branch,
            self.upstream_ahead(),
            backend,
            &self.handle,
            ctx,
        ));
    }

    fn open_rebase(&mut self, id: harmonia_core::Oid, backend: &Arc<dyn GitBackend>, ctx: &egui::Context) {
        let Some(info) = &self.info else {
            self.confirm = Some(RepoConfirm::Notice(tr().repo_reading_status().to_owned()));
            return;
        };
        let blocked = if let Some(op) = info.status.in_progress {
            Some(tr().blocked_in_progress(in_progress_label(op)))
        } else if info.status.head.branch_name().is_none() {
            Some(tr().rebase_i_detached().to_owned())
        } else if info.status.is_dirty() {
            Some(tr().rebase_i_dirty().to_owned())
        } else {
            None
        };
        if let Some(reason) = blocked {
            self.confirm = Some(RepoConfirm::Notice(reason));
            return;
        }
        self.rebase_dialog = Some(RebaseDialog::new(
            id,
            self.upstream_ahead(),
            backend,
            &self.handle,
            ctx,
        ));
    }

    /// Finestre di reset e rebase interattivo.
    fn history_dialogs(&mut self, ctx: &egui::Context, theme: &Theme) {
        let busy = self.working.is_busy();
        if let Some(dialog) = &mut self.reset_dialog {
            let dirty = self.info.as_ref().is_none_or(|i| i.status.is_dirty());
            match dialog.show(ctx, theme, busy, dirty) {
                crate::reset_dialog::Response::None => {}
                crate::reset_dialog::Response::Close => self.reset_dialog = None,
                crate::reset_dialog::Response::Start(id, mode) => {
                    self.reset_dialog = None;
                    let target = id.to_string();
                    self.working
                        .submit_msg(tr().reset_label(&id.short(8)), true, ctx, move |b, r| {
                            // Confermato senza l'avviso sulle modifiche: se ne sono comparse ora, non si perdono.
                            if mode == ResetMode::Hard && !dirty && b.status(r)?.is_dirty() {
                                return Err(harmonia_git::GitError::Command(
                                    tr().reset_became_dirty().into(),
                                ));
                            }
                            b.reset(r, &target, mode)?;
                            Ok(tr().reset_done().to_owned())
                        });
                }
            }
        }
        if let Some(dialog) = &mut self.rebase_dialog {
            match dialog.show(ctx, theme, busy) {
                crate::rebase_dialog::Response::None => {}
                crate::rebase_dialog::Response::Close => self.rebase_dialog = None,
                crate::rebase_dialog::Response::Start(base, steps) => {
                    self.rebase_dialog = None;
                    self.working
                        .submit_msg(tr().rebase_i_label(), true, ctx, move |b, r| {
                            b.rebase_interactive(r, &base, &steps).map(integration_text)
                        });
                }
            }
        }
    }

    /// Al posto dello stato non ancora letto: l'attesa, o l'errore se la lettura è fallita.
    fn no_info_label(&self, ui: &mut egui::Ui, theme: &Theme) {
        let text = match &self.info_error {
            Some(e) => RichText::new(e.as_str()).color(theme.ui.error),
            None => RichText::new(tr().repo_reading_status()).color(theme.ui.text_muted),
        };
        ui.label(text);
    }

    /// Piano di "Annulla ultima operazione", o il motivo per cui non si può.
    fn undo_plan(&self, backend: &dyn GitBackend) -> Result<UndoPlan, String> {
        let info = self
            .info
            .as_ref()
            .ok_or_else(|| tr().repo_reading_status().to_owned())?;
        if let Some(op) = info.status.in_progress {
            return Err(tr().blocked_in_progress(in_progress_label(op)));
        }
        let branch = info
            .status
            .head
            .branch_name()
            .ok_or_else(|| tr().undo_detached().to_owned())?
            .to_owned();
        // Il reflog del branch, non quello di HEAD: un rebase o un pull sono una voce sola e i checkout non ci sono.
        let entries = backend
            .reflog(&self.handle, &format!("refs/heads/{branch}"), 1)
            .map_err(|e| e.to_string())?;
        let last = entries.first().ok_or_else(|| tr().undo_nothing().to_owned())?;
        let target = last.previous.ok_or_else(|| tr().undo_nothing().to_owned())?;
        let mode = if last.action().starts_with("commit") {
            ResetMode::Soft
        } else {
            ResetMode::Keep
        };
        Ok(UndoPlan {
            branch,
            description: crate::reflog_view::short_shas(&last.message),
            entry: last.clone(),
            target,
            mode,
        })
    }

    fn open_stash_dialog(&mut self) {
        let files: Vec<(GitPath, bool, bool)> = self
            .info
            .as_ref()
            .map(|i| {
                i.status
                    .files
                    .iter()
                    .filter(|f| !f.conflicted)
                    .map(|f| {
                        let untracked = f.staged.is_none() && matches!(f.unstaged, Some(Change::Untracked));
                        (f.path.clone(), true, untracked)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Solo file non tracciati: senza includerli lo stash non avrebbe niente da salvare.
        let include_untracked = !files.is_empty() && files.iter().all(|(_, _, u)| *u);
        self.stash_dialog = Some(StashDialog {
            message: String::new(),
            include_untracked,
            files,
        });
    }

    fn stash_dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.stash_dialog else {
            return;
        };
        let busy = self.working.is_busy();
        let mut close = false;
        let mut submit = None;
        let mut gone = false;
        let modal = egui::Modal::new(egui::Id::unique("stash-dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(tr().stash_title());
            ui.label(tr().stash_intro());
            let message = ui
                .add(
                    egui::TextEdit::singleline(&mut dialog.message)
                        .hint_text(tr().stash_description_hint())
                        .desired_width(440.0),
                )
                .text_menu();
            focus_on_open(&message);
            ui.checkbox(&mut dialog.include_untracked, tr().stash_include_untracked());
            ui.label(RichText::new(tr().stash_files()).small());
            let include_untracked = dialog.include_untracked;
            egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                for (path, on, untracked) in &mut dialog.files {
                    if include_untracked || !*untracked {
                        ui.checkbox(on, path.display());
                    }
                }
            });
            let eligible = dialog.eligible().count();
            let selected = dialog.eligible().filter(|(_, on, _)| *on).count();
            let enter = submitted(&message);
            ui.horizontal(|ui| {
                let ok = selected > 0 && !busy;
                if ui
                    .add_enabled(ok, egui::Button::new(tr().stash_title()))
                    .on_disabled_hover_text(why_disabled(busy, tr().stash_nothing_chosen()))
                    .clicked()
                    || (ok && enter)
                {
                    // Tutti i file scelti = stash completo (senza elenco: include anche ciò che non compare nello status).
                    let paths = if selected == eligible {
                        Vec::new()
                    } else {
                        let chosen: std::collections::HashSet<&GitPath> = dialog
                            .eligible()
                            .filter(|(_, on, _)| *on)
                            .map(|(p, _, _)| p)
                            .collect();
                        let files = self.info.iter().flat_map(|i| &i.status.files);
                        crate::working_copy_view::paths_with_sources(
                            files.filter(|f| chosen.contains(&f.path)),
                        )
                    };
                    let message =
                        (!dialog.message.trim().is_empty()).then(|| dialog.message.trim().to_owned());
                    // I file scelti non sono più modificati: un elenco vuoto per git vuol dire «tutto».
                    if selected < eligible && paths.is_empty() {
                        gone = true;
                    } else {
                        submit = Some((message, paths, dialog.include_untracked));
                    }
                    close = true;
                }
                if ui.button(tr().cancel()).clicked() {
                    close = true;
                }
            });
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
        let dirty = !dialog.message.trim().is_empty() || dialog.files.iter().any(|(_, on, _)| !on);
        if modal.should_close() && !dirty {
            close = true;
        }
        if close {
            self.stash_dialog = None;
        }
        if gone {
            self.confirm = Some(RepoConfirm::Notice(tr().stash_files_gone().to_owned()));
        }
        if let Some((message, paths, untracked)) = submit {
            self.working.submit("Stash", true, ctx, move |b, r| {
                b.stash_push(r, message.as_deref(), &paths, untracked)
            });
        }
    }
}

/// Azioni sugli stash dalla sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StashAction {
    Show(harmonia_core::Oid),
    Apply,
    Pop,
    Drop(String),
}

/// Divide il messaggio che git dà agli stash (`On main: testo`, `WIP on main: abc1234 oggetto`) in descrizione e
/// branch. Gli stash creati senza descrizione (`WIP on …`) non hanno testo: l'oggetto che git riporta è quello del
/// commit di partenza, non dello stash.
fn stash_parts(message: &str) -> (Option<&str>, Option<&str>) {
    if let Some(rest) = message.strip_prefix("WIP on ")
        && let Some((branch, _)) = rest.split_once(": ")
    {
        return (None, Some(branch));
    }
    match message.strip_prefix("On ").and_then(|rest| rest.split_once(": ")) {
        Some((branch, text)) => (Some(text), Some(branch)),
        None => (Some(message), None),
    }
}

/// Gli stash si indicano a git per posizione (`stash@{n}`): prima di toccarne uno si controlla che in quella
/// posizione ci sia ancora quello scelto (un `git stash` da terminale sposta tutti gli altri).
fn check_stash(
    b: &dyn GitBackend,
    r: &RepoHandle,
    index: usize,
    id: harmonia_core::Oid,
) -> Result<(), harmonia_git::GitError> {
    if b.refs(r)?
        .stashes
        .iter()
        .any(|s| s.index == index && s.target == id)
    {
        Ok(())
    } else {
        Err(harmonia_git::GitError::Command(tr().stash_moved().into()))
    }
}

fn stash_title(message: &str) -> String {
    stash_parts(message).0.unwrap_or(tr().stash_untitled()).to_owned()
}

impl OpenRepo {
    fn stash_action(
        &mut self,
        index: usize,
        id: harmonia_core::Oid,
        action: StashAction,
        ctx: &egui::Context,
    ) {
        match action {
            StashAction::Show(id) => {
                self.stash_shown = Some(id);
                self.history.clear_selection();
                self.mode = Mode::History;
            }
            StashAction::Apply | StashAction::Pop => {
                let pop = action == StashAction::Pop;
                let label = if pop {
                    tr().stash_pop_label()
                } else {
                    tr().stash_apply_label()
                };
                self.working.submit_msg(label, true, ctx, move |b, r| {
                    check_stash(b, r, index, id)?;
                    b.stash_apply(r, index, pop).map(integration_text)
                });
            }
            StashAction::Drop(message) => {
                self.confirm = Some(RepoConfirm::DropStash { index, id, message });
            }
        }
    }

    /// Barra sopra il contenuto dello stash aperto: cosa è e cosa farne.
    fn stash_bar(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(id) = self.stash_shown else { return };
        let Some(stash) = self
            .info
            .as_ref()
            .and_then(|i| i.refs.stashes.iter().find(|s| s.target == id))
            .cloned()
        else {
            return;
        };
        let busy = self.working.is_busy();
        let (text, branch) = stash_parts(&stash.message);
        let mut action = None;
        egui::Frame::new()
            .fill(theme.ui.panel_bg)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                crate::layout::header_row(
                    ui,
                    "stash_bar",
                    |ui| {
                        ui.label(crate::icons::Icon::Stash.rich().color(theme.refs.stash));
                        let title = match text {
                            Some(t) => RichText::new(t).strong().color(theme.ui.text_strong),
                            None => RichText::new(tr().stash_untitled())
                                .italics()
                                .color(theme.ui.text_muted),
                        };
                        // Una descrizione lunga si accorcia: branch e pulsanti restano in vista.
                        crate::layout::truncated_label(ui, title, if branch.is_some() { 140.0 } else { 0.0 });
                        if let Some(b) = branch {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(tr().stash_on_branch(b)).color(theme.ui.text_muted),
                                )
                                .truncate(),
                            );
                        }
                    },
                    |ui| {
                        if ui
                            .small_button(crate::icons::Icon::Close.rich())
                            .on_hover_text(tr().stash_close())
                            .clicked()
                        {
                            self.stash_shown = None;
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr().repo_delete()))
                            .on_disabled_hover_text(tr().wc_busy())
                            .clicked()
                        {
                            action = Some(StashAction::Drop(stash.message.clone()));
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr().stash_pop()))
                            .on_hover_text(tr().help_stash_pop())
                            .on_disabled_hover_text(tr().wc_busy())
                            .clicked()
                        {
                            action = Some(StashAction::Pop);
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new(tr().stash_apply()))
                            .on_hover_text(tr().help_stash_apply())
                            .on_disabled_hover_text(tr().wc_busy())
                            .clicked()
                        {
                            action = Some(StashAction::Apply);
                        }
                    },
                );
            });
        if let Some(action) = action {
            self.stash_action(stash.index, stash.target, action, &ui.ctx().clone());
        }
    }
}

impl RepoView {
    /// Mostra la history (`false`) o la working copy (`true`).
    pub fn show_working_copy(&mut self, working: bool) {
        let mode = if working { Mode::WorkingCopy } else { Mode::History };
        match &mut self.state {
            State::Open(open) => open.mode = mode,
            _ => self.pending_mode = Some(mode),
        }
    }

    /// Commit da scorciatoia o palette. Fuori dalla working copy la apre soltanto: il commit parte con messaggio e
    /// file in vista, mai alla cieca.
    pub fn request_commit(&mut self) {
        if let State::Open(open) = &mut self.state {
            if open.mode == Mode::WorkingCopy {
                open.working.request_commit();
            } else {
                open.mode = Mode::WorkingCopy;
            }
        }
    }

    /// Seleziona un commit nella history (aperta da ricerca o timeline).
    pub fn reveal(&mut self, id: harmonia_core::Oid) {
        if let State::Open(open) = &mut self.state {
            open.mode = Mode::History;
            open.history.reveal(id);
        } else {
            self.pending_mode = Some(Mode::History);
            self.pending_reveal = Some(id);
        }
    }

    /// Apre la finestra "Stash" (toolbar).
    pub fn open_stash_dialog(&mut self) {
        if let State::Open(open) = &mut self.state {
            open.open_stash_dialog();
        }
    }

    /// C'è qualcosa da mettere da parte, e git può farlo?
    pub fn can_stash(&self) -> bool {
        self.has_status() && self.stash_blocked().is_none()
    }

    /// Perché non si può creare uno stash; `None` se si può o se lo stato non è ancora letto.
    pub fn stash_blocked(&self) -> Option<&'static str> {
        match &self.state {
            State::Open(open) => open.info.as_ref().and_then(|i| stash_blocked(&i.status)),
            _ => None,
        }
    }

    /// Si può creare un tag: HEAD punta a un commit (non in un repo ancora senza commit).
    pub fn can_tag(&self) -> bool {
        matches!(&self.state, State::Open(open)
            if open.info.as_ref().is_some_and(|i| !matches!(i.status.head, Head::Unborn { .. })))
    }

    /// Il repository è aperto: i comandi che non hanno bisogno dello stato possono agire.
    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open(_))
    }

    /// Status già letto (prima, `can_stash` e simili non dicono ancora niente).
    pub fn has_status(&self) -> bool {
        matches!(&self.state, State::Open(open) if open.info.is_some())
    }

    /// Repository aperto (per la configurazione git del repo nelle Impostazioni).
    pub fn handle(&self) -> Option<RepoHandle> {
        match &self.state {
            State::Open(open) => Some(open.handle.clone()),
            _ => None,
        }
    }

    /// Un checkout rifiutato da git ha già la sua finestra, con l'errore e la proposta di stash.
    pub fn shows_refused_checkout(&self) -> bool {
        matches!(&self.state, State::Open(open) if open.checkout_failed.is_some())
    }

    /// Un'operazione di scrittura è in corso.
    pub fn is_busy(&self) -> bool {
        self.working().is_some_and(WorkingCopyView::is_busy)
    }

    /// Finestra "Nuovo branch" da HEAD (menu Repository).
    pub fn open_new_branch(&mut self) {
        if let State::Open(open) = &mut self.state {
            open.branch_dialog = Some(BranchDialog::New {
                name: String::new(),
                start: None,
                checkout: true,
            });
        }
    }

    /// Finestra "Nuovo tag" su HEAD (menu Repository).
    pub fn open_new_tag(&mut self) {
        if let State::Open(open) = &mut self.state {
            open.branch_dialog = Some(BranchDialog::Tag {
                name: String::new(),
                message: String::new(),
                push: true,
                target: None,
            });
        }
    }

    /// Finestra "Aggiungi remote" (menu Repository).
    pub fn open_add_remote(&mut self) {
        if let State::Open(open) = &mut self.state {
            let first = open.info.as_ref().is_some_and(|i| i.refs.remotes.is_empty());
            open.remote_dialog = Some(RemoteDialog::Add {
                name: if first { "origin".into() } else { String::new() },
                url: String::new(),
                fetch: true,
            });
        }
    }

    /// Scheda di confronto (menu Repository): se è già aperta ci si torna, altrimenti parte dal branch corrente
    /// con l'altro lato da scegliere.
    pub fn open_compare(&mut self) {
        if let State::Open(open) = &mut self.state {
            if open.compare.is_some() {
                open.mode = Mode::Compare;
            } else {
                open.compare_request = Some((current_branch(open.info.as_ref()), String::new()));
            }
        }
    }

    /// Conferma di "Annulla ultima operazione" (o il motivo per cui non si può). Legge una riga del reflog del
    /// branch: un file piccolo, letto solo su richiesta.
    pub fn open_undo(&mut self) {
        if let State::Open(open) = &mut self.state {
            open.confirm = Some(match open.undo_plan(self.backend.as_ref()) {
                Ok(plan) => RepoConfirm::Undo(plan),
                Err(reason) => RepoConfirm::Notice(reason),
            });
        }
    }

    /// Scheda Reflog (menu Repository): la apre o ci torna.
    pub fn open_reflog(&mut self, ctx: &egui::Context) {
        if let State::Open(open) = &mut self.state {
            if open.reflog.is_none() {
                open.reflog = Some(ReflogView::open(
                    Arc::clone(&self.backend),
                    open.handle.clone(),
                    ctx,
                ));
            }
            open.mode = Mode::Reflog;
        }
    }

    /// Repository da aprire chiesto dalla vista (un submodule).
    pub fn take_open_request(&mut self) -> Option<PathBuf> {
        self.open_request.take()
    }

    /// Scrittura appena fallita (commit, stage, branch…), da mostrare nel report delle operazioni.
    pub fn take_failed_write(&mut self) -> Option<crate::working_copy_view::FailedWrite> {
        match &mut self.state {
            State::Open(open) => open.working.take_failed(),
            _ => self.kept.as_mut()?.take_failed(),
        }
    }

    /// Co-autore da salvare o dimenticare, chiesto dal riquadro di commit.
    pub fn take_co_author_change(&mut self) -> Option<crate::working_copy_view::CoAuthorChange> {
        match &mut self.state {
            State::Open(open) => open.working.co_author_change.take(),
            _ => None,
        }
    }

    pub fn apply_patch(&mut self, ctx: &egui::Context) {
        if let State::Open(open) = &mut self.state {
            open.apply_patch(ctx);
        }
    }

    /// Editor del `.gitignore` (menu Repository).
    pub fn open_gitignore(&mut self) {
        if let State::Open(open) = &mut self.state {
            open.working.ignore_request = Some(Vec::new());
        }
    }
}

/// Nome con cui indicare HEAD in un confronto: il branch corrente se c'è (più leggibile), altrimenti `HEAD`.
fn current_branch(info: Option<&RepoInfo>) -> String {
    info.and_then(|i| i.status.head.branch_name())
        .unwrap_or("HEAD")
        .to_owned()
}
