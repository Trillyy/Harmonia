//! Working copy: file in stage e non, diff con stage/unstage/scarta di blocchi e righe, casella di commit.
//!
//! Ogni scrittura è un job esclusivo sul JobRunner (mai due scritture insieme sullo stesso repo). Le operazioni
//! distruttive (scartare modifiche, cancellare file non tracciati) chiedono conferma dicendo cosa si perde.

use harmonia_i18n::tr;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText, Sense, Stroke, vec2};
use harmonia_core::conflict::{Choice, ConflictBlock, Segment, conflict_count, parse as parse_conflicts};
use harmonia_core::diff::{DiffContent, DiffRow, LineKind};
use harmonia_core::patch::{Direction, FilePatch, FolderEntry, HunkSelection, Whole};
use harmonia_core::repo::{
    Change, CommitOptions, FileStatus, GitPath, Head, PatchTarget, RepoHandle, RepoStatus,
};
use harmonia_git::failures::CommandFailure;
use harmonia_git::{GitBackend, GitError};
use harmonia_theme::Theme;
use harmonia_workspace::JobRunner;

use crate::detail_view::pane_note;
use crate::patch_colors::{self, RowColors};
use crate::repo_view::why_disabled;
use crate::task::Task;
use crate::text_menu::{TextMenuExt, submitted};

/// Patch del file selezionato con quello che serve a mostrarla (diff con le parole cambiate, posizione di ogni
/// riga nella patch), calcolati una volta nel thread di caricamento invece che a ogni frame.
#[derive(Debug)]
struct LoadedPatch {
    patch: FilePatch,
    diff: harmonia_core::diff::FileDiff,
    positions: Vec<Option<(usize, usize)>>,
    /// Cifre del numero di riga più alto.
    digits: usize,
}

impl LoadedPatch {
    fn new(patch: FilePatch, path: GitPath) -> Self {
        let diff = patch.to_file_diff(path);
        let positions = patch.row_positions();
        let digits = match &diff.content {
            DiffContent::Text {
                rows,
                additions,
                deletions,
                ..
            } => crate::detail_view::number_digits(rows, *additions, *deletions),
            _ => 0,
        };
        Self {
            patch,
            diff,
            positions,
            digits,
        }
    }
}

impl std::ops::Deref for LoadedPatch {
    type Target = FilePatch;

    fn deref(&self) -> &FilePatch {
        &self.patch
    }
}

/// Patch letta, con i colori provvisori presi da quella mostrata prima.
type PatchResult = Result<(LoadedPatch, RowColors), String>;

/// Calcolo dei colori di sintassi in corso.
#[derive(Debug)]
struct ColorTask {
    patch: Arc<LoadedPatch>,
    syntax_theme: String,
    task: Task<Option<RowColors>>,
}

/// File mostrato nel diff: quale lato (in stage / non in stage).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Selected {
    path: GitPath,
    staged: bool,
    untracked: bool,
    /// In conflitto: invece del diff si mostra la vista di risoluzione.
    conflicted: bool,
    /// Rinominato in stage: nome che aveva prima.
    from: Option<GitPath>,
}

impl Selected {
    fn of(f: &FileStatus, staged: bool) -> Self {
        Self {
            path: f.path.clone(),
            staged,
            untracked: !staged && matches!(f.unstaged, Some(Change::Untracked)),
            conflicted: !staged && f.conflicted,
            from: match &f.staged {
                Some(Change::Renamed { from }) if staged => Some(from.clone()),
                _ => None,
            },
        }
    }

    /// File o cartella non tracciati, aperti senza una voce dello status.
    fn untracked(path: GitPath) -> Self {
        Self {
            path,
            staged: false,
            untracked: true,
            conflicted: false,
            from: None,
        }
    }
}

/// Percorsi dei file; dei file rinominati in stage anche quello vecchio, che nell'index risulta cancellato: senza,
/// un unstage o uno stash annullerebbe solo metà della rinomina.
pub(crate) fn paths_with_sources<'a>(files: impl IntoIterator<Item = &'a FileStatus>) -> Vec<GitPath> {
    files
        .into_iter()
        .flat_map(|f| {
            let from = match &f.staged {
                Some(Change::Renamed { from }) => Some(from.clone()),
                _ => None,
            };
            std::iter::once(f.path.clone()).chain(from)
        })
        .collect()
}

/// `path` è la cartella `folder` o sta dentro di lei.
fn in_folder(path: &GitPath, folder: &GitPath) -> bool {
    let f = folder.as_bytes();
    let f = f.strip_suffix(b"/").unwrap_or(f);
    let p = path.as_bytes();
    p.strip_suffix(b"/").unwrap_or(p) == f || (p.starts_with(f) && p.get(f.len()) == Some(&b'/'))
}

/// File in conflitto aperto nella vista di risoluzione.
#[derive(Debug)]
struct ConflictState {
    path: GitPath,
    /// Blocchi letti dal file, o il motivo per cui non è stato possibile (binario, marcatori non validi).
    segments: Result<Vec<Segment>, String>,
    choices: Vec<Option<Choice>>,
    /// Testo da cui vengono i blocchi: prima di salvare si controlla che sul disco ci sia ancora questo.
    text: String,
}

impl ConflictState {
    fn has_choices(&self) -> bool {
        self.choices.iter().any(Option::is_some)
    }

    fn read(path: GitPath, result: Result<String, String>) -> Self {
        let (segments, text) = match result {
            Ok(text) => (parse_conflicts(&text).map_err(|e| e.to_string()), text),
            Err(e) => (Err(e), String::new()),
        };
        let n = segments.as_ref().map_or(0, |s| conflict_count(s));
        Self {
            path,
            segments,
            choices: vec![None; n],
            text,
        }
    }

    fn blocks(&self) -> Vec<&ConflictBlock> {
        self.segments
            .iter()
            .flatten()
            .filter_map(|s| match s {
                Segment::Conflict(c) => Some(c),
                Segment::Common(_) => None,
            })
            .collect()
    }

    /// Riprende le scelte fatte su una lettura precedente dello stesso file, per i blocchi rimasti identici.
    fn carry_choices(&mut self, old: &Self) {
        let before = old.blocks();
        let choices: Vec<Option<Choice>> = {
            let now = self.blocks();
            let same_count = now.len() == before.len();
            now.iter()
                .enumerate()
                .map(|(i, block)| {
                    if same_count && before[i] == *block {
                        return old.choices[i];
                    }
                    // Blocchi spostati: se ce ne sono di uguali con scelte diverse non si può sapere qual è questo.
                    let mut found = before
                        .iter()
                        .zip(&old.choices)
                        .filter(|(b, _)| *b == block)
                        .map(|(_, choice)| *choice);
                    let first = found.next()?;
                    found.all(|c| c == first).then_some(first)?
                })
                .collect()
        };
        self.choices = choices;
    }
}

type JobResult = (Result<String, String>, Vec<Arc<CommandFailure>>);

/// Scrittura fallita: l'app la mostra nel report delle operazioni, come gli errori di push e pull.
#[derive(Debug)]
pub struct FailedWrite {
    pub label: String,
    pub error: String,
    pub failures: Vec<Arc<CommandFailure>>,
    pub elapsed: std::time::Duration,
}

/// Scrittura in corso o appena terminata.
#[derive(Debug)]
struct WriteJob {
    label: String,
    slot: Arc<Mutex<Option<JobResult>>>,
    /// Dopo il successo va ricaricata anche la history (nuovi commit, branch).
    refs_changed: bool,
    started: std::time::Instant,
    /// È un commit: a successo il messaggio scritto si svuota. Se fallisce (es. un hook lo blocca) resta, per
    /// correggere e riprovare senza riscriverlo.
    commit: Option<Committed>,
    /// Salva le scelte fatte sul conflitto di questo file: a successo non servono più. Se fallisce restano.
    resolves: Option<GitPath>,
}

/// Casella di commit al momento dell'invio.
#[derive(Debug, PartialEq, Eq)]
struct Committed {
    subject: String,
    body: String,
    amend: bool,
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
    /// Cartella non tracciata da cui si è aperto il file mostrato (che nello status non compare da solo): resta
    /// evidenziata nella lista e il diff offre di tornarci.
    folder_back: Option<GitPath>,
    /// File scelti con Ctrl/Maiusc+clic o Maiusc+frecce, tutti nella stessa lista (`marked_staged`). Vuoto: solo
    /// `selected`. Stage, unstage e scarta della lista agiscono su questi quando sono più di uno.
    marked: Vec<GitPath>,
    marked_staged: bool,
    /// Inizio degli intervalli (Maiusc+clic, Maiusc+frecce).
    file_anchor: Option<GitPath>,
    /// Selezione spostata dalla tastiera: la riga va portata in vista.
    scroll_to_selected: bool,
    patch: Option<Result<Arc<LoadedPatch>, String>>,
    patch_task: Option<(Selected, Task<PatchResult>)>,
    /// Colori di sintassi delle righe di `patch` (vuoto finché non arrivano, o se il file non si colora).
    colors: Arc<RowColors>,
    /// Tema di sintassi di `colors`; `None` se vanno (ri)calcolati per la patch mostrata.
    colors_theme: Option<String>,
    color_task: Option<ColorTask>,
    conflict: Option<ConflictState>,
    /// Altri file in conflitto con delle scelte già fatte: si ritrovano riaprendoli.
    conflicts_aside: Vec<ConflictState>,
    conflict_task: Option<(Selected, Task<Result<String, String>>)>,
    /// Richiesta di aprire history o blame di un file (la gestisce la vista del repo).
    pub file_request: Option<crate::file_view::FileRequest>,
    /// Richiesta di aprire l'editor del `.gitignore` con queste regole da aggiungere (la gestisce la vista del repo).
    pub ignore_request: Option<Vec<String>>,
    /// Righe scelte: (blocco, riga) in `FilePatch::hunks`.
    lines: BTreeSet<(usize, usize)>,
    anchor: Option<(usize, usize)>,
    subject: String,
    body: String,
    amend: bool,
    /// Messaggio scritto prima di attivare Amend (che lo sostituisce con quello dell'ultimo commit): torna
    /// disattivandolo.
    draft_before_amend: Option<(String, String)>,
    /// Messaggio dell'ultimo commit messo nella casella da Amend: finché resta quello non c'è niente da perdere.
    amend_loaded: Option<(String, String)>,
    signoff: bool,
    /// Valore delle impostazioni da cui viene `signoff`: se cambia lì, cambia anche qui.
    signoff_default: bool,
    amend_task: Option<Task<Result<String, String>>>,
    /// Messaggi recenti e co-autori: letti in background alla prima apertura di uno dei due menu, di nuovo alla
    /// prima apertura dopo un commit.
    helpers: Option<harmonia_git::CommitHelpers>,
    helpers_task: Option<Task<Result<harmonia_git::CommitHelpers, String>>>,
    /// Modello di commit: letto una volta all'apertura della Working copy (`None` finché non arriva).
    template: Option<Option<String>>,
    template_task: Option<Task<Result<Option<String>, String>>>,
    co_author_search: String,
    /// Finestra «Nuovo co-autore»: nome ed email.
    co_author_dialog: Option<(String, String)>,
    /// Co-autore da salvare o dimenticare nelle impostazioni (le gestisce l'app).
    pub co_author_change: Option<CoAuthorChange>,
    job: Option<WriteJob>,
    message: Option<(String, bool)>,
    /// Scrittura fallita da passare al report delle operazioni (la ritira l'app).
    failed: Option<FailedWrite>,
    confirm: Option<Confirm>,
    /// Opzioni con cui è stata letta la patch mostrata.
    diff_options: harmonia_core::diff::DiffOptions,
    /// File di cui l'utente ha chiesto il diff nonostante la dimensione.
    show_large: Option<GitPath>,
}

impl WorkingCopyView {
    pub fn new(backend: Arc<dyn GitBackend>, runner: Arc<JobRunner>, repo: RepoHandle) -> Self {
        Self {
            backend,
            runner,
            repo,
            selected: None,
            folder_back: None,
            marked: Vec::new(),
            marked_staged: false,
            file_anchor: None,
            scroll_to_selected: false,
            patch: None,
            patch_task: None,
            colors: Arc::default(),
            colors_theme: None,
            color_task: None,
            conflict: None,
            conflicts_aside: Vec::new(),
            conflict_task: None,
            file_request: None,
            ignore_request: None,
            lines: BTreeSet::new(),
            anchor: None,
            subject: String::new(),
            body: String::new(),
            amend: false,
            draft_before_amend: None,
            amend_loaded: None,
            commit_requested: false,
            signoff: crate::prefs::get().signoff,
            signoff_default: crate::prefs::get().signoff,
            diff_options: crate::prefs::get().diff_options(),
            show_large: None,
            amend_task: None,
            helpers: None,
            helpers_task: None,
            template: None,
            template_task: None,
            co_author_search: String::new(),
            co_author_dialog: None,
            co_author_change: None,
            job: None,
            message: None,
            failed: None,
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

    pub fn take_failed(&mut self) -> Option<FailedWrite> {
        self.failed.take()
    }

    /// C'è del lavoro che andrebbe perso chiudendo la vista: un messaggio di commit scritto dall'utente o le scelte
    /// fatte su un conflitto.
    pub fn has_draft(&self) -> bool {
        let empty = |s: &str, b: &str| s.trim().is_empty() && b.trim().is_empty();
        let template = self.template.as_ref().and_then(Option::as_deref);
        let written = |s: &str, b: &str| {
            !empty(s, b) && template.is_none_or(|t| normalize_message(&compose(s, b)) != template_message(t))
        };
        let message = if self.amend {
            let pending = self.draft_before_amend.as_ref();
            pending.is_some_and(|(s, b)| written(s, b))
                || self
                    .amend_loaded
                    .as_ref()
                    .is_some_and(|(s, b)| *s != self.subject || *b != self.body)
        } else {
            written(&self.subject, &self.body)
        };
        message
            || !self.conflicts_aside.is_empty()
            || self.conflict.as_ref().is_some_and(ConflictState::has_choices)
    }

    /// Passa al conflitto di `path` (o a nessuno): le scelte fatte su quello mostrato si mettono da parte.
    fn switch_conflict(&mut self, path: Option<&GitPath>) {
        if self.conflict.as_ref().map(|c| &c.path) == path {
            return;
        }
        self.conflicts_aside
            .extend(self.conflict.take().filter(ConflictState::has_choices));
        self.conflict = path
            .and_then(|p| self.conflicts_aside.iter().position(|c| c.path == *p))
            .map(|i| self.conflicts_aside.remove(i));
    }

    /// Da conservare quando si passa a un altro repo: c'è qualcosa da non perdere o una scrittura di cui va ancora
    /// letto l'esito.
    pub fn worth_keeping(&self) -> bool {
        self.is_busy() || self.failed.is_some() || self.has_draft()
    }

    /// Mette da parte la vista di un repo che si lascia: tiene messaggio, scrittura in corso e scelte sui conflitti e
    /// libera il resto (diff, colori, richieste), che si rilegge tornando.
    pub fn park(&mut self) {
        self.selected = None;
        self.switch_conflict(None);
        self.conflict_task = None;
        self.folder_back = None;
        self.marked = Vec::new();
        self.file_anchor = None;
        self.patch = None;
        self.patch_task = None;
        self.colors = Arc::default();
        self.colors_theme = None;
        self.color_task = None;
        self.lines = BTreeSet::new();
        self.anchor = None;
        self.helpers = None;
        self.helpers_task = None;
        self.confirm = None;
        self.commit_requested = false;
    }

    /// Torna in uso per il repo appena riaperto.
    pub fn resume(&mut self, repo: RepoHandle) {
        self.repo = repo;
    }

    /// Commit da scorciatoia (stesse condizioni del pulsante).
    pub fn request_commit(&mut self) {
        self.commit_requested = true;
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some()
    }

    fn select(&mut self, sel: Selected, ctx: &egui::Context) {
        if self
            .folder_back
            .as_ref()
            .is_some_and(|f| !in_folder(&sel.path, f))
        {
            self.folder_back = None;
        }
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
            self.switch_conflict(Some(&sel.path));
            self.selected = Some(sel.clone());
            self.patch = None;
            self.conflict_task = Some((sel, task));
            return;
        }
        self.switch_conflict(None);
        let (backend, repo, s) = (Arc::clone(&self.backend), self.repo.clone(), sel.clone());
        self.diff_options = crate::prefs::get().diff_options();
        let options = harmonia_core::diff::DiffOptions {
            ignore_size_limit: self.show_large.as_ref() == Some(&sel.path),
            ..self.diff_options
        };
        let shown = match &self.patch {
            Some(Ok(p)) if self.selected.as_ref() == Some(&sel) => {
                Some((Arc::clone(p), Arc::clone(&self.colors)))
            }
            _ => None,
        };
        let task = Task::spawn("working-patch", ctx, move || {
            let patch = match &s.from {
                Some(from) => backend.renamed_patch(&repo, from, &s.path, &options),
                None => backend.working_patch_with(&repo, &s.path, s.staged, s.untracked, &options),
            }
            .map_err(|e| e.to_string())?;
            let loaded = LoadedPatch::new(patch, s.path.clone());
            let colors = shown
                .filter(|(old, _)| old.patch != loaded.patch)
                .map(|(old, colors)| patch_colors::carry(&old.diff, &colors, &loaded.diff))
                .unwrap_or_default();
            Ok((loaded, colors))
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
        // Conflitti risolti per altra via (versione intera, merge tool, terminale): le scelte non servono più.
        let open = |c: &ConflictState| status.files.iter().any(|f| f.conflicted && f.path == c.path);
        self.conflicts_aside.retain(open);
        self.conflict.take_if(|c| !open(c));
        let Some(sel) = self.selected.clone() else { return };
        if let Some(folder) = &self.folder_back
            && !status
                .files
                .iter()
                .any(|f| &f.path == folder && matches!(f.unstaged, Some(Change::Untracked)))
        {
            self.folder_back = None;
        }
        // Il file potrebbe essere passato all'altro lato o sparito.
        let file = status.files.iter().find(|f| f.path == sel.path);
        // Un file aperto dall'elenco di una cartella non tracciata non ha una voce sua nello status.
        let inside_folder = file.is_none() && sel.untracked && self.folder_back.is_some();
        let still_there = inside_folder
            || file.is_some_and(|f| {
                if sel.conflicted {
                    f.conflicted
                } else if sel.staged {
                    f.staged.is_some()
                } else {
                    f.unstaged.is_some()
                }
            });
        if still_there {
            // Stesso lato, ma il resto può essere cambiato: un file nuovo messo in stage solo in parte ora è
            // tracciato, e il suo diff è quello rispetto all'index.
            let sel = file.map_or(sel.clone(), |f| Selected::of(f, sel.staged));
            self.select(sel, ctx);
        } else if let Some(f) = file {
            self.select(Selected::of(f, f.staged.is_some() && !f.conflicted), ctx);
        } else {
            self.selected = None;
            self.patch = None;
            self.lines.clear();
            self.anchor = None;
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
        // Una scrittura alla volta: sostituire `job` perderebbe l'esito di quella in corso.
        let label: String = label.into();
        if self.job.is_some() {
            tracing::debug!(op = %label, "scrittura rifiutata: un'altra è in corso");
            self.message = Some((tr().wc_busy().to_owned(), true));
            return;
        }
        let slot = Arc::new(Mutex::new(None));
        let (backend, repo, out, ctx) = (
            Arc::clone(&self.backend),
            self.repo.clone(),
            Arc::clone(&slot),
            ctx.clone(),
        );
        self.runner.submit(self.repo.git_dir.clone(), true, move || {
            let (result, failures) =
                harmonia_git::failures::capture(|| work(backend.as_ref(), &repo).map_err(|e| e.to_string()));
            *out.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((result, failures));
            ctx.request_repaint();
        });
        self.message = None;
        self.job = Some(WriteJob {
            label,
            slot,
            refs_changed,
            started: std::time::Instant::now(),
            commit: None,
            resolves: None,
        });
    }

    /// Ritira i risultati; restituisce cosa la vista del repo deve aggiornare.
    pub fn poll(&mut self) -> AfterWrite {
        if let Some((sel, task)) = &self.patch_task
            && let Some(result) = task.take()
        {
            if Some(sel) == self.selected.as_ref() {
                // Le righe scelte sono posizioni nel diff: se il contenuto è cambiato (modifica esterna) indicherebbero
                // altre righe, e «Scarta» perderebbe quelle sbagliate.
                let (same_lines, same_patch) = match (&self.patch, &result) {
                    (Some(Ok(old)), Ok((new, _))) => (old.hunks == new.hunks, old.patch == new.patch),
                    _ => (false, false),
                };
                if !same_lines {
                    self.lines.clear();
                    self.anchor = None;
                }
                // Patch identica (cambiava altro nel repo): si tiene quella mostrata, con i colori già calcolati.
                if !same_patch {
                    self.colors_theme = None;
                    self.patch = Some(result.map(|(patch, colors)| {
                        self.colors = Arc::new(colors);
                        Arc::new(patch)
                    }));
                }
            }
            self.patch_task = None;
        }
        if let Some((sel, task)) = &self.conflict_task
            && let Some(result) = task.take()
        {
            if Some(sel) == self.selected.as_ref() {
                let chosen = self.conflict.take_if(|c| c.has_choices());
                self.conflict = Some(match (chosen, result) {
                    // Non è cambiato, o non si è riusciti a rileggerlo: le scelte restano.
                    (Some(old), Ok(text)) if old.text == text => old,
                    (Some(old), Err(_)) => old,
                    (Some(old), result) => {
                        let mut new = ConflictState::read(sel.path.clone(), result);
                        new.carry_choices(&old);
                        new
                    }
                    (None, result) => ConflictState::read(sel.path.clone(), result),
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
                    self.amend_loaded = Some((self.subject.clone(), self.body.clone()));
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
        // `job` si toglie solo a esito arrivato: finché la scrittura gira deve restare (spinner, pulsanti
        // disabilitati) e il suo esito va ritirato al frame in cui arriva.
        if let Some((result, failures)) = finished
            && let Some(job) = self.job.take()
        {
            after.refresh_status = true;
            match result {
                Ok(text) => {
                    after.reload_history = job.refs_changed;
                    if let Some(path) = &job.resolves {
                        self.conflict.take_if(|c| c.path == *path);
                        self.conflicts_aside.retain(|c| c.path != *path);
                    }
                    if job.refs_changed {
                        // Nuovi commit: messaggi recenti e co-autori da rileggere.
                        self.helpers = None;
                    }
                    if let Some(sent) = job.commit {
                        // Testo cambiato mentre il commit girava: è già il messaggio del prossimo.
                        let edited = sent.amend == self.amend
                            && (sent.subject != self.subject || sent.body != self.body);
                        let draft = self.draft_before_amend.take();
                        // Amend tolto mentre girava: nella casella è già tornato il messaggio di prima.
                        let restored = sent.amend && !self.amend;
                        if !edited && !restored {
                            // Il messaggio lasciato in sospeso attivando Amend torna al suo posto.
                            (self.subject, self.body) = draft.filter(|_| sent.amend).unwrap_or_default();
                        }
                        self.amend = false;
                        // Come git, il modello si ripropone a ogni commit.
                        self.fill_template();
                    }
                    self.message = Some((format!("{}: {text}", job.label), false));
                }
                Err(e) => {
                    tracing::warn!(op = %job.label, error = %harmonia_git::redact_credentials(&e), "operazione fallita");
                    self.failed = Some(FailedWrite {
                        label: job.label,
                        error: e,
                        failures,
                        elapsed: job.started.elapsed(),
                    });
                }
            }
        }
        after
    }

    /// Ritira i colori di sintassi pronti e li chiede se mancano o se il tema è cambiato. Un calcolo alla volta: con
    /// un file riscritto di continuo se ne accumulerebbero.
    fn update_colors(
        &mut self,
        patch: &Arc<LoadedPatch>,
        sel: &Selected,
        theme: &Theme,
        ctx: &egui::Context,
    ) {
        if let Some(job) = &self.color_task {
            let Some(colors) = job.task.take() else { return };
            if Arc::ptr_eq(&job.patch, patch) {
                self.colors = Arc::new(colors.unwrap_or_default());
                self.colors_theme = Some(job.syntax_theme.clone());
            }
            self.color_task = None;
        }
        let syntax_theme = &theme.diff.syntax_theme;
        if self.colors_theme.as_ref() == Some(syntax_theme) || patch.hunks.is_empty() {
            return;
        }
        let (backend, repo, loaded) = (Arc::clone(&self.backend), self.repo.clone(), Arc::clone(patch));
        let (name, staged) = (syntax_theme.clone(), sel.staged);
        self.color_task = Some(ColorTask {
            patch: Arc::clone(patch),
            syntax_theme: syntax_theme.clone(),
            task: Task::spawn("wc-highlight", ctx, move || {
                patch_colors::compute(
                    backend.as_ref(),
                    &repo,
                    &loaded.patch,
                    &loaded.diff,
                    staged,
                    &name,
                )
            }),
        });
    }

    /// Raccoglie gli aiuti letti in background; il modello si chiede una volta sola e, all'arrivo, riempie il
    /// messaggio se è vuoto.
    fn poll_helpers(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.helpers_task.as_ref().and_then(Task::take) {
            self.helpers_task = None;
            self.helpers = Some(result.unwrap_or_else(|error| {
                tracing::warn!(%error, "aiuti al messaggio di commit");
                harmonia_git::CommitHelpers::default()
            }));
        }
        if let Some(result) = self.template_task.as_ref().and_then(Task::take) {
            self.template_task = None;
            let template = result.unwrap_or_else(|error| {
                tracing::warn!(%error, "modello di commit");
                None
            });
            self.template = Some(template);
            self.fill_template();
        }
        if self.template.is_none() && self.template_task.is_none() {
            let (backend, repo) = (Arc::clone(&self.backend), self.repo.clone());
            self.template_task = Some(Task::spawn("commit-template", ctx, move || {
                backend.commit_template(&repo).map_err(|e| e.to_string())
            }));
        }
    }

    /// Mette il modello di commit (se c'è) nella casella vuota.
    fn fill_template(&mut self) {
        if let Some(Some(template)) = &self.template
            && !self.amend
            && self.subject.is_empty()
            && self.body.is_empty()
        {
            let (subject, body) = split_message(template);
            self.subject = subject.to_owned();
            self.body = body.to_owned();
        }
    }

    fn request_helpers(&mut self, ctx: &egui::Context) {
        if self.helpers.is_none() && self.helpers_task.is_none() {
            let (backend, repo) = (Arc::clone(&self.backend), self.repo.clone());
            self.helpers_task = Some(Task::spawn("commit-helpers", ctx, move || {
                backend.commit_helpers(&repo).map_err(|e| e.to_string())
            }));
        }
    }

    /// Menu «Recenti» e «Co-autore» accanto al titolo del riquadro di commit.
    fn message_helpers(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let mut chosen_message: Option<String> = None;
        let mut chosen_author: Option<String> = None;
        let mut opened = false;
        let helpers = self.helpers.as_ref();
        let search = &mut self.co_author_search;
        let prefs = crate::prefs::get();
        let saved = &prefs.co_authors;
        let mut forget: Option<String> = None;
        let mut new_co_author = false;
        ui.menu_button(
            crate::icons::label(crate::icons::Icon::History, tr().wc_recent()),
            |ui| {
                opened = true;
                // Larghezza fissa: egui dimensiona il menu sul primo frame, che mostra solo la rotellina.
                ui.set_min_width(HELPER_MENU_WIDTH);
                let Some(helpers) = helpers else {
                    ui.spinner();
                    return;
                };
                if helpers.recent.is_empty() {
                    ui.label(tr().wc_recent_none());
                }
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for message in &helpers.recent {
                        let first = message.lines().next().unwrap_or_default();
                        let short: String = first.chars().take(60).collect();
                        if ui.button(short).on_hover_text(message.as_str()).clicked() {
                            chosen_message = Some(message.clone());
                            ui.close();
                        }
                    }
                });
            },
        )
        .response
        .on_hover_text(tr().wc_recent_help());
        ui.menu_button(
            crate::icons::label(crate::icons::Icon::Blame, tr().wc_co_author()),
            |ui| {
                opened = true;
                // Larghezza fissa: egui dimensiona il menu sul primo frame, che mostra solo la rotellina.
                ui.set_min_width(HELPER_MENU_WIDTH);
                let has_history = helpers.is_some_and(|h| !h.co_authors.is_empty());
                if !saved.is_empty() || has_history {
                    ui.add(
                        egui::TextEdit::singleline(search)
                            .hint_text(tr().wc_co_author_search())
                            .desired_width(HELPER_MENU_WIDTH),
                    )
                    .text_menu();
                }
                let needle = search.trim().to_lowercase();
                let matches = |a: &str| needle.is_empty() || a.to_lowercase().contains(&needle);
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    if !saved.is_empty() {
                        ui.label(RichText::new(tr().wc_co_author_saved()).small().color(muted));
                        for author in saved.iter().filter(|a| matches(a)) {
                            let button = ui.button(author.as_str());
                            if button.clicked() {
                                chosen_author = Some(author.clone());
                                ui.close();
                            }
                            button.context_menu(|ui| {
                                if ui.button(tr().wc_co_author_forget()).clicked() {
                                    forget = Some(author.clone());
                                    ui.close();
                                }
                            });
                        }
                        ui.separator();
                    }
                    ui.label(RichText::new(tr().wc_co_author_history()).small().color(muted));
                    match helpers {
                        None => {
                            ui.spinner();
                        }
                        Some(h) if h.co_authors.is_empty() => {
                            ui.label(tr().wc_co_author_none());
                        }
                        Some(h) => {
                            for author in h.co_authors.iter().filter(|a| matches(a) && !is_saved(saved, a)) {
                                if ui.button(author.as_str()).clicked() {
                                    chosen_author = Some(author.clone());
                                    ui.close();
                                }
                            }
                        }
                    }
                });
                ui.separator();
                if ui
                    .button(crate::icons::label(
                        crate::icons::Icon::Add,
                        tr().wc_co_author_new(),
                    ))
                    .on_hover_text(tr().wc_co_author_new_help())
                    .clicked()
                {
                    new_co_author = true;
                    ui.close();
                }
            },
        )
        .response
        .on_hover_text(tr().wc_co_author_help());
        if opened {
            self.request_helpers(ui.ctx());
        }
        if let Some(message) = chosen_message {
            let (subject, body) = message.split_once('\n').unwrap_or((&message, ""));
            self.subject = subject.trim().to_owned();
            self.body = body.trim().to_owned();
        }
        if let Some(author) = chosen_author {
            self.body = with_co_author(&self.body, &author);
            self.co_author_search.clear();
        }
        if let Some(author) = forget {
            self.co_author_change = Some(CoAuthorChange::Forget(author));
        }
        if new_co_author {
            self.co_author_dialog = Some((String::new(), String::new()));
        }
    }

    /// Finestra «Nuovo co-autore»: salva nelle impostazioni e aggiunge la riga al messaggio.
    fn co_author_dialog(&mut self, ctx: &egui::Context, theme: &Theme) {
        let Some((name, email)) = &mut self.co_author_dialog else {
            return;
        };
        let mut close = false;
        let mut save: Option<String> = None;
        let modal = egui::Modal::new(egui::Id::unique("co-author-dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(tr().wc_co_author_new_title());
            ui.label(
                RichText::new(tr().wc_co_author_new_help())
                    .small()
                    .color(theme.ui.text_muted),
            );
            ui.add_space(6.0);
            let enter = egui::Grid::new("co-author-fields")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.label(tr().wc_co_author_name());
                    let first = ui
                        .add(egui::TextEdit::singleline(name).desired_width(260.0))
                        .text_menu();
                    // Appena aperta, il cursore va nel nome.
                    crate::text_menu::focus_on_open(&first);
                    ui.end_row();
                    ui.label(tr().wc_co_author_email());
                    let second = ui
                        .add(egui::TextEdit::singleline(email).desired_width(260.0))
                        .text_menu()
                        .on_hover_text(tr().wc_co_author_email_help());
                    ui.end_row();
                    submitted(&first) || submitted(&second)
                })
                .inner;
            let author = manual_co_author(name, email);
            let blank = name.trim().is_empty() && email.trim().is_empty();
            if !blank && author.is_none() {
                ui.label(
                    RichText::new(tr().wc_co_author_invalid())
                        .small()
                        .color(theme.ui.warning),
                );
            } else if let Some(a) = &author
                && is_saved(&crate::prefs::get().co_authors, a)
            {
                ui.label(
                    RichText::new(tr().wc_co_author_exists())
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(author.is_some(), egui::Button::new(tr().wc_co_author_save()))
                    .clicked()
                    || (enter && author.is_some())
                {
                    save = author.clone();
                }
                if ui.button(tr().cancel()).clicked() {
                    close = true;
                }
            });
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
        if modal.should_close() && name.trim().is_empty() && email.trim().is_empty() {
            close = true;
        }
        if let Some(author) = save {
            if !is_saved(&crate::prefs::get().co_authors, &author) {
                self.co_author_change = Some(CoAuthorChange::Save(author.clone()));
            }
            self.body = with_co_author(&self.body, &author);
            close = true;
        }
        if close {
            self.co_author_dialog = None;
        }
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
                self.select(Selected::of(f, staged), &ctx);
            }
        }
        let wc_files_panel = crate::layout::left(ui, "wc_files", 340.0)
            .resizable(true)
            .size_range(crate::layout::side_range(ui.available_width(), 200.0, 640.0, 0.5))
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
        if self.marked.len() > 1 {
            let present: HashSet<&GitPath> = side.iter().map(|f| &f.path).collect();
            self.marked.retain(|p| present.contains(p));
        } else {
            self.marked.retain(|p| side.iter().any(|f| &f.path == p));
        }
        // Nessuna scelta (apertura, file spostato da una scrittura): vale il file mostrato.
        if self.marked.is_empty()
            && let Some(sel) = &self.selected
        {
            self.marked = vec![sel.path.clone()];
            self.marked_staged = sel.staged;
            self.file_anchor = Some(sel.path.clone());
        }
        self.keyboard(ui, &staged, &unstaged, ctx);
        let staged_flags = self.marked_flags(true, &staged);
        let unstaged_flags = self.marked_flags(false, &unstaged);
        let marked_staged = self.marked_files(true, &staged, &staged_flags);
        let marked_unstaged = self.marked_files(false, &unstaged, &unstaged_flags);
        let scroll = std::mem::take(&mut self.scroll_to_selected);

        egui::ScrollArea::vertical()
            .id_salt("wc_lists")
            .auto_shrink(false)
            .show(ui, |ui| {
                crate::layout::header_row(
                    ui,
                    "wc_staged",
                    |ui| {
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
                    },
                    |ui| {
                        let (label, files) = match &marked_staged {
                            Some(m) => (tr().wc_unstage_selected(m.len()), m.clone()),
                            None => (tr().wc_unstage_all().to_owned(), staged.clone()),
                        };
                        if ui
                            .add_enabled(!busy && !files.is_empty(), egui::Button::new(label).small())
                            .on_disabled_hover_text(why_disabled(busy, tr().out_nothing_staged()))
                            .clicked()
                        {
                            let paths = paths_with_sources(files.iter().copied());
                            self.submit("Unstage", false, ctx, move |b, r| b.unstage(r, &paths));
                        }
                    },
                );
                self.file_rows(ui, theme, (&staged, &staged_flags), true, (busy, scroll), ctx);
                ui.add_space(8.0);
                crate::layout::header_row(
                    ui,
                    "wc_unstaged",
                    |ui| {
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
                    },
                    |ui| {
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
                                // Un file in conflitto non si scarta: si risolve.
                                !busy && files.iter().any(|f| f.unstaged.is_some()),
                                egui::Button::new(discard_label).small(),
                            )
                            .on_disabled_hover_text(why_disabled(busy, tr().wc_nothing_to_discard()))
                            .clicked()
                        {
                            self.confirm = Some(discard_files(files.iter().copied()));
                        }
                        if ui
                            .add_enabled(!busy && !files.is_empty(), egui::Button::new(stage_label).small())
                            .on_disabled_hover_text(why_disabled(busy, tr().out_nothing_to_stage()))
                            .clicked()
                        {
                            self.stage_files(&files, ctx);
                        }
                    },
                );
                let list = (unstaged.as_slice(), unstaged_flags.as_slice());
                self.file_rows(ui, theme, list, false, (busy, scroll), ctx);
                if status.files.is_empty() {
                    ui.label(RichText::new(tr().wc_no_changes()).color(muted));
                }
            });
    }

    /// Righe di una lista di file. Si disegnano solo quelle in vista: una working copy può averne migliaia. `flags`:
    /// per ogni file, se è tra quelli scelti.
    fn file_rows(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        (list, flags): (&[&FileStatus], &[bool]),
        staged: bool,
        (busy, scroll): (bool, bool),
        ctx: &egui::Context,
    ) {
        if list.is_empty() {
            return;
        }
        let gap = ui.spacing().item_spacing.y;
        let row_h = crate::layout::button_row_height(ui);
        let pitch = row_h + gap;
        #[allow(clippy::cast_precision_loss)]
        let height = pitch * list.len() as f32 - gap;
        let (_, area) = ui.allocate_space(vec2(ui.available_width(), height));
        let row_rect = |i: usize| {
            #[allow(clippy::cast_precision_loss)]
            let top = area.top() + i as f32 * pitch;
            egui::Rect::from_min_size(egui::pos2(area.left(), top), vec2(area.width(), row_h))
        };
        if scroll && let Some(i) = list.iter().position(|f| self.is_showing(f, staged)) {
            ui.scroll_to_rect(row_rect(i), None);
        }
        let clip = ui.clip_rect();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (first, last) = (
            ((clip.top() - area.top()) / pitch).floor().max(0.0) as usize,
            ((clip.bottom() - area.top()) / pitch).ceil().max(0.0) as usize,
        );
        for i in first..last.min(list.len()) {
            let f = list[i];
            let mut row = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("wc-file", staged, &f.path))
                    .max_rect(row_rect(i)),
            );
            if let Some(action) = self.file_row(&mut row, theme, f, staged, busy, flags[i]) {
                self.handle_row(action, f, list, ctx);
            }
        }
    }

    /// Il file è quello mostrato nel diff (o la cartella da cui lo si è aperto).
    fn is_showing(&self, f: &FileStatus, staged: bool) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|s| s.path == f.path && s.staged == staged)
            || (!staged && self.folder_back.as_ref() == Some(&f.path))
    }

    /// Mette in stage i file. Per quelli in conflitto `git add` vale come «risolto»: come con «Segna come
    /// risolto», si rifiuta se nel file restano i marcatori di conflitto.
    fn stage_files(&mut self, files: &[&FileStatus], ctx: &egui::Context) {
        // Di ogni file in conflitto anche il percorso sul disco, per cercarvi i marcatori.
        let files: Vec<(GitPath, Option<std::path::PathBuf>)> = files
            .iter()
            .map(|f| (f.path.clone(), f.conflicted.then(|| self.full_path(&f.path))))
            .collect();
        self.submit_msg("Stage", false, ctx, move |b, r| {
            let total = files.len();
            let ready: Vec<GitPath> = files
                .into_iter()
                .filter(|(_, full)| {
                    full.as_ref().is_none_or(|full| {
                        let text = std::fs::read_to_string(full).unwrap_or_default();
                        !harmonia_core::conflict::has_markers(&text)
                    })
                })
                .map(|(path, _)| path)
                .collect();
            if ready.is_empty() && total > 0 {
                return Err(GitError::Command(tr().conflict_markers_left().into()));
            }
            b.stage(r, &ready)?;
            // I file con i marcatori restano fuori: metterli in stage li segnerebbe come risolti.
            Ok(match total - ready.len() {
                0 => tr().wc_done().to_owned(),
                left => tr().wc_stage_except(left),
            })
        });
    }

    /// File scelti di una lista, se sono più di uno (altrimenti i bottoni della lista agiscono su tutti).
    fn marked_files<'a>(
        &self,
        staged: bool,
        list: &[&'a FileStatus],
        flags: &[bool],
    ) -> Option<Vec<&'a FileStatus>> {
        (self.marked_staged == staged && self.marked.len() > 1).then(|| {
            list.iter()
                .zip(flags)
                .filter_map(|(f, marked)| marked.then_some(*f))
                .collect()
        })
    }

    /// Per ogni file di una lista, se è tra quelli scelti.
    fn marked_flags(&self, staged: bool, list: &[&FileStatus]) -> Vec<bool> {
        if self.marked_staged != staged {
            return vec![false; list.len()];
        }
        let marked: HashSet<&GitPath> = self.marked.iter().collect();
        list.iter().map(|f| marked.contains(&f.path)).collect()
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
        self.select(Selected::of(f, staged), ctx);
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
        // Con un modale o un menu aperto i tasti sono suoi: Esc che lo chiude non deve azzerare la scelta.
        if ui.memory(|m| m.focused().is_some() || m.top_modal_layer().is_some())
            || self.confirm.is_some()
            || egui::Popup::is_any_open(ctx)
        {
            return;
        }
        let Some(sel) = self.selected.clone() else { return };
        let list = if sel.staged { staged } else { unstaged };
        // Un file aperto da una cartella non tracciata non è nella lista: vale la riga della cartella.
        let row = |path: &GitPath| list.iter().position(|f| &f.path == path);
        let folder = self.folder_back.as_ref().filter(|_| !sel.staged);
        let Some(pos) = row(&sel.path).or_else(|| folder.and_then(row)) else {
            return;
        };
        // Prima le combinazioni con Maiusc: egui ignora un Maiusc in più, quindi le frecce semplici le prenderebbero.
        let (ext_up, ext_down, up, down, all, esc) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
                i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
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
            let path = list[pos].path.clone();
            self.marked = vec![path.clone()];
            self.marked_staged = sel.staged;
            self.file_anchor = Some(path);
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
                let flags = self.marked_flags(side, list);
                self.marked_files(side, list, &flags).unwrap_or_default()
            }
            _ => vec![f],
        };
        match action {
            RowAction::Select { staged, modifiers } => self.click_file(f, staged, modifiers, list, ctx),
            RowAction::Stage => self.stage_files(&group, ctx),
            RowAction::Unstage => {
                let paths = paths_with_sources(group);
                self.submit("Unstage", false, ctx, move |b, r| b.unstage(r, &paths));
            }
            RowAction::Discard => self.confirm = Some(discard_files(group.into_iter())),
            RowAction::History | RowAction::Blame => {
                let tab = if matches!(action, RowAction::History) {
                    crate::file_view::FileTab::History
                } else {
                    crate::file_view::FileTab::Blame
                };
                // Una rinomina in stage non è ancora in HEAD: lì il file ha il nome di prima.
                let path = match &f.staged {
                    Some(Change::Renamed { from } | Change::Copied { from }) => from.clone(),
                    _ => path,
                };
                self.file_request = Some(crate::file_view::FileRequest { path, at: None, tab });
            }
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
        marked: bool,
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
        let is_selected = marked || self.is_showing(f, staged);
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
                .on_disabled_hover_text(tr().wc_busy())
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
                let modifiers = ui.input(|i| i.modifiers);
                action = Some(RowAction::Select { staged, modifiers });
            }
            response.context_menu(|ui| {
                // Un file che non è mai stato in un commit non ha né storia né blame.
                let committed = match &f.staged {
                    None => !matches!(f.unstaged, Some(Change::Untracked)),
                    Some(change) => *change != Change::Added,
                };
                if committed {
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
                }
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
                    if ui
                        .add_enabled(
                            !busy && f.unstaged.is_some(),
                            egui::Button::new(tr().wc_discard_changes()),
                        )
                        .on_disabled_hover_text(why_disabled(busy, tr().wc_nothing_to_discard()))
                        .clicked()
                    {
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
        self.poll_helpers(ctx);
        self.co_author_dialog(ctx, theme);
        crate::layout::header_row(
            ui,
            "wc_commit",
            |ui| {
                ui.label(
                    RichText::new(tr().sec_commit())
                        .small()
                        .strong()
                        .color(theme.ui.text_muted),
                );
            },
            |ui| self.message_helpers(ui, theme),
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
        // Un messaggio lungo scorre: il pulsante Commit e la lista dei file devono restare visibili.
        egui::ScrollArea::vertical()
            .id_salt("wc_body")
            .max_height((ui.available_height() * 0.35).max(48.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.body)
                        .hint_text(tr().wc_body_hint())
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .text_menu();
            });
        ui.horizontal(|ui| {
            // Senza commit (repo appena creato) non c'è niente da correggere.
            let unborn = matches!(status.head, Head::Unborn { .. });
            if unborn && self.amend {
                self.amend = false;
                if let Some((subject, body)) = self.draft_before_amend.take() {
                    self.subject = subject;
                    self.body = body;
                }
            }
            if ui
                .add_enabled(!unborn, egui::Checkbox::new(&mut self.amend, "Amend"))
                .on_hover_text(tr().help_amend())
                .changed()
            {
                if self.amend {
                    // Il messaggio scritto finora non si perde: torna se si toglie Amend.
                    self.draft_before_amend = Some((self.subject.clone(), self.body.clone()));
                    self.amend_loaded = None;
                    self.load_amend_message(&status.head, ctx);
                } else {
                    self.amend_task = None;
                    if let Some((subject, body)) = self.draft_before_amend.take() {
                        self.subject = subject;
                        self.body = body;
                    }
                }
            }
            let default = crate::prefs::get().signoff;
            if default != self.signoff_default {
                self.signoff_default = default;
                self.signoff = default;
            }
            ui.checkbox(&mut self.signoff, "Sign-off")
                .on_hover_text(tr().help_signoff());
        });
        let message = compose(&self.subject, &self.body);
        // Come git, che rifiuta un messaggio uguale al modello.
        let template_unchanged = self
            .template
            .as_ref()
            .and_then(Option::as_deref)
            .is_some_and(|t| template_message(t) == normalize_message(&message));
        if template_unchanged {
            ui.label(
                RichText::new(tr().wc_template_unchanged())
                    .small()
                    .color(theme.ui.warning),
            );
        }
        // Perché non si può fare il commit adesso, se non si può.
        let blocked = if self.is_busy() {
            Some(tr().wc_busy())
        } else if status.conflicts() > 0 {
            Some(tr().wc_resolve_conflicts_first())
        } else if staged == 0 && !self.amend {
            Some(tr().out_nothing_staged())
        } else if self.subject.trim().is_empty() {
            Some(tr().wc_subject_missing())
        } else if template_unchanged {
            Some(tr().wc_template_unchanged())
        } else {
            None
        };
        let can_commit = blocked.is_none();
        ui.horizontal(|ui| {
            let label = if self.amend { "Amend commit" } else { "Commit" };
            let requested = std::mem::take(&mut self.commit_requested);
            if requested && let Some(reason) = blocked {
                self.message = Some((reason.to_owned(), true));
            }
            let mut button = ui.add_enabled(can_commit, egui::Button::new(label));
            if let Some(reason) = blocked {
                button = button.on_disabled_hover_text(reason);
            }
            if button.clicked() || (requested && can_commit) {
                let options = CommitOptions {
                    amend: self.amend,
                    signoff: self.signoff,
                };
                let sent = Committed {
                    subject: self.subject.clone(),
                    body: self.body.clone(),
                    amend: self.amend,
                };
                self.submit(label, true, ctx, move |b, r| {
                    // Lo stato mostrato può essere vecchio (modifiche fatte fuori da Harmonia): si ricontrolla
                    // qui, nel job, che ci sia qualcosa in stage. L'amend può anche solo cambiare il messaggio.
                    if !options.amend && !b.status(r)?.files.iter().any(|f| f.staged.is_some()) {
                        return Err(GitError::Command(tr().out_nothing_staged().into()));
                    }
                    b.create_commit(r, &message, options)
                });
                if let Some(job) = &mut self.job {
                    job.commit = Some(sent);
                }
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
        self.update_colors(&patch, &sel, theme, ctx);
        let busy = self.is_busy();
        let mut back = None;
        crate::layout::wrapped_header(ui, |ui| {
            if let Some(folder) = self.folder_back.as_ref().filter(|f| **f != sel.path)
                && ui
                    .small_button(tr().wc_back_to_folder(folder.display().trim_end_matches('/')))
                    .clicked()
            {
                back = Some(folder.clone());
            }
            let side = if sel.staged {
                tr().wc_staged()
            } else {
                tr().wc_unstaged()
            };
            crate::layout::truncated_label(
                ui,
                RichText::new(sel.path.display())
                    .strong()
                    .color(theme.ui.text_strong),
                110.0,
            );
            ui.label(RichText::new(side).small().color(muted));
            if !self.lines.is_empty() {
                ui.separator();
                ui.label(RichText::new(tr().wc_chosen_lines(self.lines.len())).small());
                let selection = self.line_selection();
                if sel.staged {
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().wc_unstage_lines()))
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        self.apply(&patch, &selection, PatchTarget::Unstage, ctx);
                    }
                } else {
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr().wc_stage_lines()))
                        .on_disabled_hover_text(tr().wc_busy())
                        .clicked()
                    {
                        self.apply(&patch, &selection, PatchTarget::Stage, ctx);
                    }
                    if !sel.untracked
                        && ui
                            .add_enabled(!busy, egui::Button::new(tr().wc_discard_lines()))
                            .on_disabled_hover_text(tr().wc_busy())
                            .clicked()
                    {
                        self.ask_discard(&patch, &selection, &sel.path);
                    }
                }
                if ui.button(tr().wc_deselect()).clicked() {
                    self.lines.clear();
                    self.anchor = None;
                }
            }
        });
        if let Some(folder) = back {
            self.select(Selected::untracked(folder), ctx);
            return;
        }
        match &patch.whole {
            None => {}
            Some(Whole::Binary) => {
                pane_note(ui, RichText::new(tr().wc_whole_binary()).color(muted));
                return;
            }
            Some(Whole::TooLarge { size }) => {
                let size = tr().detail_bytes(*size);
                let text = RichText::new(tr().wc_whole_too_large(&size)).color(muted);
                if crate::detail_view::too_large_note(ui, text) {
                    self.show_large = Some(sel.path.clone());
                    self.select(sel.clone(), ctx);
                }
                return;
            }
            Some(Whole::NestedRepo) => {
                pane_note(ui, RichText::new(tr().wc_nested_repo()).color(theme.ui.warning));
                return;
            }
            Some(Whole::Folder { files, more }) => {
                self.folder_panel(ui, theme, &sel.path, files, *more, busy, ctx);
                return;
            }
        }
        if patch.hunks.is_empty() {
            pane_note(ui, RichText::new(tr().wc_no_content_diff()).color(muted));
            return;
        }
        if self.diff_options.ignore_whitespace {
            // La patch senza spazi non corrisponde al file: niente staging per blocchi o righe.
            help_line(
                ui,
                RichText::new(tr().wc_whitespace_whole_file())
                    .small()
                    .color(muted),
            );
        } else {
            help_line(ui, RichText::new(tr().wc_line_help()).small().color(muted));
        }
        self.patch_rows(ui, theme, &patch, &sel, busy, ctx);
    }

    /// Cartella non tracciata: i file che `git add` aggiungerebbe, ognuno apribile per vederne il contenuto.
    #[allow(clippy::too_many_arguments)]
    fn folder_panel(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        folder: &GitPath,
        files: &[FolderEntry],
        more: usize,
        busy: bool,
        ctx: &egui::Context,
    ) {
        let muted = theme.ui.text_muted;
        let mut stage = false;
        crate::layout::wrapped_header(ui, |ui| {
            ui.label(RichText::new(tr().wc_folder_header(files.len() + more)).color(theme.ui.text_strong));
            stage = ui
                .add_enabled(
                    !busy && !files.is_empty(),
                    egui::Button::new(tr().wc_stage_folder()),
                )
                .on_disabled_hover_text(why_disabled(busy, tr().out_nothing_to_stage()))
                .clicked();
        });
        if stage {
            let p = folder.clone();
            self.submit("Stage", false, ctx, move |b, r| b.stage(r, &[p]));
        }
        if files.is_empty() {
            pane_note(ui, RichText::new(tr().wc_folder_empty()).color(muted));
            return;
        }
        help_line(ui, RichText::new(tr().wc_folder_help()).small().color(muted));
        // I percorsi si mostrano relativi alla cartella.
        let base = folder.as_bytes();
        let skip = base.strip_suffix(b"/").unwrap_or(base).len() + 1;
        let row_h = crate::layout::button_row_height(ui);
        let rows = files.len() + usize::from(more > 0);
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt(("wc_folder", folder))
            .auto_shrink(false)
            .show_rows(ui, row_h, rows, |ui, range| {
                for i in range {
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        let Some(entry) = files.get(i) else {
                            ui.label(RichText::new(tr().wc_folder_more(more)).small().color(muted));
                            return;
                        };
                        let bytes = entry.path.as_bytes();
                        let name = String::from_utf8_lossy(bytes.get(skip..).unwrap_or(bytes));
                        if entry.repo {
                            ui.label(RichText::new(format!("{name}/")).color(muted));
                            ui.label(
                                RichText::new(tr().wc_nested_repo_entry())
                                    .small()
                                    .color(theme.ui.warning),
                            );
                            return;
                        }
                        if ui
                            .add(egui::Button::selectable(false, name.as_ref()).truncate())
                            .clicked()
                        {
                            open = Some(entry.path.clone());
                        }
                        if let Some(size) = entry.size {
                            ui.label(RichText::new(tr().detail_bytes(size)).small().color(muted));
                        }
                    });
                }
            });
        if let Some(path) = open {
            self.folder_back = Some(folder.clone());
            self.select(Selected::untracked(path), ctx);
        }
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
        self.anchor = None;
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
        let colors = Arc::clone(&self.colors);
        let muted = theme.ui.text_muted;
        let font = FontId::monospace(theme.typography.size);
        let row_h = (theme.typography.size * theme.typography.line_height + 4.0).round();
        #[allow(clippy::cast_precision_loss)]
        let num_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * patch.digits.max(5) as f32;
        let gutter = num_w * 2.0 + 40.0;
        let mut clicked: Option<((usize, usize), bool)> = None;
        let mut hunk_action: Option<(usize, PatchTarget)> = None;
        let partial = !self.diff_options.ignore_whitespace;

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // Le intestazioni dei blocchi sono `horizontal`, alti almeno così: devono misurare quanto le altre righe.
            ui.spacing_mut().interact_size.y = row_h;
            egui::ScrollArea::both()
                // Ogni file (e ogni lato) ha la sua posizione: con un id solo si aprirebbe dov'era il precedente.
                .id_salt(("wc_diff", &sel.path, sel.staged))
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
                                    colors.get(i).map(Vec::as_slice),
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
                                    // Accorciata: i pulsanti del blocco devono vedersi senza scorrere di lato.
                                    let header = RichText::new(header).monospace().color(muted);
                                    if partial {
                                        ui.scope(|ui| {
                                            ui.set_max_width((ui.clip_rect().width() - 240.0).max(100.0));
                                            ui.add(egui::Label::new(header).truncate());
                                        });
                                    } else {
                                        ui.label(header);
                                    }
                                    ui.add_space(12.0);
                                    if !partial {
                                    } else if sel.staged {
                                        if ui
                                            .add_enabled(
                                                !busy,
                                                egui::Button::new(tr().wc_unstage_hunk()).small(),
                                            )
                                            .on_disabled_hover_text(tr().wc_busy())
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
                                            .on_disabled_hover_text(tr().wc_busy())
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
                                                .on_disabled_hover_text(tr().wc_busy())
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
        let busy = self.is_busy();
        let mut decision: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::unique("wc-confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(tr().confirm());
            match confirm {
                Confirm::DiscardFiles { tracked, untracked } => {
                    if !tracked.is_empty() {
                        ui.label(tr().wc_discard_tracked(tracked.len()));
                        list(ui, "discard-tracked", tracked);
                    }
                    if !untracked.is_empty() {
                        ui.label(tr().wc_discard_untracked(untracked.len()));
                        list(ui, "discard-untracked", untracked);
                    }
                }
                Confirm::DiscardPatch { path, lines, .. } => {
                    ui.label(tr().wc_discard_patch(*lines, path.display()));
                }
            }
            ui.label(RichText::new(tr().wc_cannot_undo()).strong());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy, egui::Button::new(tr().wc_discard()))
                    .on_disabled_hover_text(tr().wc_busy())
                    .clicked()
                {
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
                self.anchor = None;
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

fn list(ui: &mut egui::Ui, id: &str, paths: &[GitPath]) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(160.0)
        .show(ui, |ui| {
            for p in paths {
                ui.label(RichText::new(p.display()).monospace());
            }
        });
}

/// Riga di aiuto sopra un diff, rientrata come le intestazioni.
fn help_line(ui: &mut egui::Ui, text: RichText) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(8, 0))
        .show(ui, |ui| ui.label(text));
}

/// Risoluzione dei conflitti di un file.
impl WorkingCopyView {
    fn conflict_panel(&mut self, ui: &mut egui::Ui, theme: &Theme, sel: &Selected, ctx: &egui::Context) {
        let muted = theme.ui.text_muted;
        let busy = self.is_busy();
        let path = sel.path.clone();
        crate::layout::wrapped_header(ui, |ui| {
            crate::layout::truncated_label(
                ui,
                RichText::new(path.display()).strong().color(theme.ui.text_strong),
                90.0,
            );
            ui.label(
                RichText::new(tr().conflict_in_conflict())
                    .small()
                    .color(theme.status.conflict),
            );
        });
        crate::layout::wrapped_header(ui, |ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(tr().conflict_all_ours()))
                .on_disabled_hover_text(tr().wc_busy())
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
                .on_disabled_hover_text(tr().wc_busy())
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
                .on_disabled_hover_text(tr().wc_busy())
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
                .on_disabled_hover_text(tr().wc_busy())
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
        let ConflictState {
            segments,
            choices,
            text: original,
            ..
        } = state;
        let segments = match segments {
            Ok(s) => &*s,
            Err(e) => {
                pane_note(
                    ui,
                    RichText::new(tr().conflict_by_hunk_unavailable(e)).color(theme.ui.warning),
                );
                pane_note(ui, RichText::new(tr().conflict_use_buttons()).color(muted));
                return;
            }
        };
        let total = choices.len();
        let chosen = choices.iter().filter(|c| c.is_some()).count();
        let mut save = false;
        crate::layout::wrapped_header(ui, |ui| {
            ui.label(tr().conflict_progress(chosen, total));
            if ui
                .add_enabled(
                    !busy && chosen == total && total > 0,
                    egui::Button::new(tr().conflict_save_resolved()),
                )
                .on_disabled_hover_text(why_disabled(busy, tr().conflict_choose_first()))
                .clicked()
            {
                save = true;
            }
        });
        let font = FontId::monospace(theme.typography.size);
        let mut block = 0;
        egui::ScrollArea::vertical()
            .id_salt(("conflict", &path))
            .auto_shrink(false)
            .show(ui, |ui| {
                for segment in segments {
                    match segment {
                        Segment::Common(text) => common_text(ui, theme, text, &font),
                        Segment::Conflict(c) => {
                            let i = block;
                            block += 1;
                            let choice = &mut choices[i];
                            let border = if choice.is_some() {
                                theme.status.ok
                            } else {
                                theme.status.conflict
                            };
                            egui::Frame::new()
                                .stroke(Stroke::new(1.0, border))
                                .corner_radius(theme.shape.radius)
                                .inner_margin(egui::Margin::same(6))
                                .show(ui, |ui| {
                                    crate::layout::wrapped(ui, |ui| {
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
        if save && let Some(text) = harmonia_core::conflict::resolve(segments, choices) {
            let original = original.clone();
            let (p, full) = (path.clone(), self.full_path(&path));
            self.submit(tr().conflict_resolved_label(), false, ctx, move |b, r| {
                // Modificato altrove nel frattempo (editor, merge tool): scriverci sopra perderebbe quelle modifiche.
                let now = std::fs::read(&full).map_err(|e| GitError::Command(e.to_string()))?;
                if now != original.as_bytes() {
                    return Err(GitError::Command(tr().conflict_changed_on_disk().into()));
                }
                std::fs::write(&full, text).map_err(|e| GitError::Command(e.to_string()))?;
                b.stage(r, &[p])
            });
            if let Some(job) = &mut self.job {
                job.resolves = Some(path);
            }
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
            "{}\n{}\n{}",
            lines[..KEEP].join("\n"),
            tr().conflict_hidden_lines(hidden),
            lines[lines.len() - KEEP..].join("\n")
        )
    } else {
        lines.join("\n")
    };
    if !shown.is_empty() {
        // Allineato al testo dei blocchi in conflitto (bordo, margine del riquadro e del testo).
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(11, 0))
            .show(ui, |ui| {
                ui.label(RichText::new(shown).font(font.clone()).color(theme.ui.text_muted));
            });
    }
}

/// Modifica ai co-autori salvati, chiesta dal riquadro di commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoAuthorChange {
    Save(String),
    Forget(String),
}

/// Email tra `<` e `>` in minuscolo: due righe con la stessa email sono la stessa persona.
fn co_author_email(author: &str) -> String {
    author
        .rsplit_once('<')
        .map_or(author, |(_, rest)| rest.trim_end_matches('>'))
        .trim()
        .to_lowercase()
}

/// `true` se tra i salvati c'è già qualcuno con la stessa email.
fn is_saved(saved: &[String], author: &str) -> bool {
    let email = co_author_email(author);
    saved.iter().any(|s| co_author_email(s) == email)
}

/// `Nome <email>` scritto a mano, se valido: nome ed email non vuoti, email con `@`, niente `<`, `>` o a capo
/// (romperebbero la riga `Co-authored-by`).
fn manual_co_author(name: &str, email: &str) -> Option<String> {
    let (name, email) = (name.trim(), email.trim());
    let clean = |s: &str| !s.is_empty() && !s.contains(['<', '>', '\n', '\r']);
    let at = email
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty());
    (clean(name) && clean(email) && at && !email.contains(char::is_whitespace))
        .then(|| format!("{name} <{email}>"))
}

/// Larghezza dei menu «Recenti» e «Co-autore».
const HELPER_MENU_WIDTH: f32 = 280.0;

/// Aggiunge `Co-authored-by: autore` in fondo al corpo, nel blocco delle righe finali (trailer) se c'è già;
/// niente se la riga esiste.
fn with_co_author(body: &str, author: &str) -> String {
    let line = format!("Co-authored-by: {author}");
    let body = body.trim_end();
    if body.lines().any(|l| l.trim() == line) {
        return body.to_owned();
    }
    // Come git: i trailer sono l'ultimo paragrafo, separato da una riga vuota, fatto solo di righe `Chiave: valore`.
    let is_trailer = |l: &str| {
        l.split_once(": ")
            .is_some_and(|(key, _)| !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '-'))
    };
    // Senza righe vuote il corpo intero è l'ultimo paragrafo (il soggetto ne è separato).
    let last = body.rsplit_once("\n\n").map_or(body, |(_, last)| last);
    let in_trailers = last.lines().all(is_trailer);
    match (body.is_empty(), in_trailers) {
        (true, _) => line,
        (false, true) => format!("{body}\n{line}"),
        (false, false) => format!("{body}\n\n{line}"),
    }
}

/// Titolo e corpo di un modello di commit, come si mettono nelle due caselle.
fn split_message(text: &str) -> (&str, &str) {
    let (subject, body) = text.split_once('\n').unwrap_or((text, ""));
    (subject, body.trim())
}

/// Messaggio di commit dalle due caselle, con la riga vuota tra titolo e corpo.
fn compose(subject: &str, body: &str) -> String {
    if body.trim().is_empty() {
        subject.trim().to_owned()
    } else {
        format!("{}\n\n{}", subject.trim(), body.trim())
    }
}

/// Il messaggio che si otterrebbe lasciando il modello com'è: passa dalle due caselle, che aggiungono una riga vuota
/// dopo il titolo anche se il modello non l'aveva.
fn template_message(template: &str) -> String {
    let (subject, body) = split_message(template);
    normalize_message(&compose(subject, body))
}

/// Messaggio senza spazi in fondo alle righe e senza righe vuote ai bordi, per il confronto con il modello.
fn normalize_message(text: &str) -> String {
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}
