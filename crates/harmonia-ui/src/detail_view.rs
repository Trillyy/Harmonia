//! Dettaglio del commit selezionato: metadati, file cambiati e diff con syntax highlighting.
//!
//! Tre passi in background, ognuno mostrato appena pronto: dettaglio commit → diff del file → colori di sintassi.
//! Le risposte arrivate tardi (selezione cambiata nel frattempo) vengono scartate. L'highlighting ha una cache
//! per blob e tema di sintassi: tornare su un file già visto è immediato.

use harmonia_i18n::tr;
use std::collections::VecDeque;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{CollapsingHeader, Color32, FontId, RichText, Sense, Stroke, vec2};
use harmonia_core::Oid;
use harmonia_core::diff::{
    CommitDetail, Comparison, DiffContent, DiffLine, DiffRow, FileChange, FileDiff, LineKind, Signature,
};
use harmonia_core::repo::{Change, RepoHandle};
use harmonia_git::GitBackend;
use harmonia_syntax::Highlighted;
use harmonia_theme::Theme;

use crate::list_nav;
use crate::task::Task;

/// Risultati di highlighting tenuti in memoria (blob × nome del file × tema di sintassi).
const HIGHLIGHT_CACHE: usize = 32;
/// Caratteri massimi disegnati per riga del diff (righe minificate).
const MAX_LINE_CHARS: usize = 2000;

/// Blob, nome del file (decide il linguaggio: lo stesso contenuto può avere nomi diversi) e tema di sintassi.
type HighlightKey = (Oid, String, String);
pub(crate) type Highlights = (Option<Arc<Highlighted>>, Option<Arc<Highlighted>>);
/// Esito di un lavoro di highlighting: un risultato per lato (vecchio/nuovo) mancante in cache.
type HighlightResults = Vec<(HighlightKey, Option<Highlighted>)>;

/// Commit mostrati per lato in un confronto.
const COMPARE_COMMITS: usize = 500;

#[derive(Debug)]
struct Pending<T> {
    /// Richiesta a cui risponde (generazione, file): se non è più quella corrente, il risultato si scarta.
    key: (u64, usize),
    task: Task<T>,
}

/// Cosa mostra il pannello.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    Commit(Oid),
    /// Uno stash: le modifiche ai file tracciati più gli eventuali file non tracciati (terzo genitore).
    Stash(Oid),
    /// Confronto tra due revisioni (branch, tag, SHA), vedi [`GitBackend::compare`].
    Compare {
        base: String,
        target: String,
        from_merge_base: bool,
    },
}

#[derive(Debug, PartialEq)]
enum Loaded {
    Commit(Arc<CommitDetail>),
    Compare(Arc<Comparison>),
}

impl Loaded {
    fn files(&self) -> &[FileChange] {
        match self {
            Self::Commit(c) => &c.files,
            Self::Compare(c) => &c.files,
        }
    }
}

type LoadResult = (u64, Result<Loaded, String>);

#[derive(Debug)]
pub struct DetailView {
    backend: Arc<dyn GitBackend>,
    repo: RepoHandle,
    subject: Option<Subject>,
    /// Cresce a ogni nuova richiesta: distingue le risposte arrivate in ritardo.
    generation: u64,
    commit: Option<Result<Loaded, String>>,
    commit_task: Option<Task<LoadResult>>,
    /// Rilettura di ciò che è già mostrato, che resta in vista finché non arriva.
    refresh_task: Option<Task<LoadResult>>,
    /// Commit scelto da una lista del confronto, da mostrare nella history (lo gestisce la vista del repo).
    pub reveal_request: Option<Oid>,
    file: Option<usize>,
    /// File in vista nell'ultimo frame (navigazione con le frecce).
    files_view: list_nav::View,
    diff: Option<Result<Arc<FileDiff>, String>>,
    diff_task: Option<Pending<Result<FileDiff, String>>>,
    highlights: Highlights,
    /// Tema di sintassi di `highlights`: se l'app ne usa un altro i colori vanno ricalcolati.
    highlights_theme: String,
    highlight_task: Option<Pending<HighlightResults>>,
    cache: VecDeque<(HighlightKey, Option<Arc<Highlighted>>)>,
    /// Richiesta di aprire history o blame di un file (la gestisce la vista del repo).
    pub file_request: Option<crate::file_view::FileRequest>,
    diff_options: harmonia_core::diff::DiffOptions,
    /// File (generazione, indice) di cui l'utente ha chiesto il diff nonostante la dimensione.
    show_large: Option<(u64, usize)>,
}

impl DetailView {
    pub fn new(backend: Arc<dyn GitBackend>, repo: RepoHandle) -> Self {
        Self {
            backend,
            repo,
            subject: None,
            generation: 0,
            commit: None,
            commit_task: None,
            refresh_task: None,
            reveal_request: None,
            file: None,
            files_view: list_nav::View::default(),
            diff: None,
            diff_task: None,
            highlights: (None, None),
            highlights_theme: String::new(),
            highlight_task: None,
            cache: VecDeque::new(),
            file_request: None,
            diff_options: crate::prefs::get().diff_options(),
            show_large: None,
        }
    }

    /// Mostra il commit `id` (nessun lavoro se è già quello mostrato).
    pub fn select_commit(&mut self, id: Oid, ctx: &egui::Context) {
        self.select(Subject::Commit(id), ctx);
    }

    /// Mostra `subject` (nessun lavoro se è già quello mostrato; per rileggerlo: [`Self::reload`]).
    pub fn select(&mut self, subject: Subject, ctx: &egui::Context) {
        if self.subject.as_ref() != Some(&subject) {
            self.subject = Some(subject);
            self.reload(ctx);
        }
    }

    /// Mostra `subject` rileggendolo anche se è già quello mostrato (es. un confronto tra branch che nel frattempo
    /// si sono spostati).
    pub fn load(&mut self, subject: Subject, ctx: &egui::Context) {
        self.subject = Some(subject);
        self.reload(ctx);
    }

    /// Rilegge ciò che è mostrato senza toglierlo di vista: cambia qualcosa solo se il risultato è diverso, e il file
    /// scelto resta scelto.
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if matches!(self.commit, Some(Ok(_))) {
            self.refresh_task = self.load_task(ctx);
        } else {
            self.reload(ctx);
        }
    }

    fn apply_refresh(&mut self, result: Result<Loaded, String>, ctx: &egui::Context) {
        if let (Some(Ok(old)), Ok(new)) = (&self.commit, &result)
            && old == new
        {
            return;
        }
        let path = match (&self.commit, self.file) {
            (Some(Ok(old)), Some(i)) => old.files().get(i).map(|f| f.path.clone()),
            _ => None,
        };
        let file = result.as_ref().ok().and_then(|new| {
            let same = new.files().iter().position(|f| Some(&f.path) == path.as_ref());
            same.or((!new.files().is_empty()).then_some(0))
        });
        self.generation += 1;
        self.commit = Some(result);
        self.file = None;
        self.diff = None;
        self.diff_task = None;
        self.highlights = (None, None);
        self.highlight_task = None;
        if let Some(i) = file {
            self.select_file(i, ctx);
        }
    }

    fn reload(&mut self, ctx: &egui::Context) {
        if self.subject.is_none() {
            return;
        }
        self.generation += 1;
        self.commit = None;
        self.file = None;
        self.diff = None;
        self.diff_task = None;
        self.highlights = (None, None);
        self.highlight_task = None;
        self.refresh_task = None;
        self.commit_task = self.load_task(ctx);
    }

    fn load_task(&self, ctx: &egui::Context) -> Option<Task<LoadResult>> {
        let subject = self.subject.clone()?;
        let (backend, repo, generation) = (Arc::clone(&self.backend), self.repo.clone(), self.generation);
        Some(Task::spawn("commit-detail", ctx, move || {
            let loaded = match subject {
                Subject::Commit(id) => backend.commit(&repo, &id).map(|c| Loaded::Commit(Arc::new(c))),
                Subject::Stash(id) => {
                    stash(backend.as_ref(), &repo, &id).map(|c| Loaded::Commit(Arc::new(c)))
                }
                Subject::Compare {
                    base,
                    target,
                    from_merge_base,
                } => backend
                    .compare(&repo, &base, &target, from_merge_base, COMPARE_COMMITS)
                    .map(|c| Loaded::Compare(Arc::new(c))),
            };
            (generation, loaded.map_err(|e| e.to_string()))
        }))
    }

    pub fn is_loading(&self) -> bool {
        self.commit_task.is_some() || self.refresh_task.is_some()
    }

    fn select_file(&mut self, index: usize, ctx: &egui::Context) {
        let Some(Ok(loaded)) = &self.commit else {
            return;
        };
        let Some(change) = loaded.files().get(index).cloned() else {
            return;
        };
        let id = self.generation;
        self.file = Some(index);
        self.diff = None;
        self.highlights = (None, None);
        self.highlight_task = None;
        let (backend, repo) = (Arc::clone(&self.backend), self.repo.clone());
        let options = harmonia_core::diff::DiffOptions {
            ignore_size_limit: self.show_large == Some((id, index)),
            ..self.diff_options
        };
        let task = Task::spawn("file-diff", ctx, move || {
            backend
                .file_diff_with(&repo, &change, &options)
                .map_err(|e| e.to_string())
        });
        self.diff_task = Some(Pending {
            key: (id, index),
            task,
        });
    }

    fn current_key(&self) -> Option<(u64, usize)> {
        Some((self.generation, self.file?))
    }

    fn cached(&self, key: &HighlightKey) -> Option<Option<Arc<Highlighted>>> {
        self.cache.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    fn start_highlight(
        &mut self,
        diff: &FileDiff,
        change: &FileChange,
        syntax_theme: &str,
        ctx: &egui::Context,
    ) {
        syntax_theme.clone_into(&mut self.highlights_theme);
        let path = diff.path.display().into_owned();
        let name = diff.path.file_name().into_owned();
        let sides = [
            (change.old, diff.old_text.clone()),
            (change.new, diff.new_text.clone()),
        ];
        let mut todo = Vec::new();
        let mut results: [Option<Arc<Highlighted>>; 2] = [None, None];
        for (i, (blob, text)) in sides.into_iter().enumerate() {
            let (Some(blob), Some(text)) = (blob, text) else {
                continue;
            };
            let key = (blob, name.clone(), syntax_theme.to_owned());
            match self.cached(&key) {
                Some(hit) => results[i] = hit,
                None => todo.push((i, key, text)),
            }
        }
        let [old, new] = results;
        self.highlights = (old, new);
        if todo.is_empty() {
            return;
        }
        let Some(request) = self.current_key() else { return };
        let task = Task::spawn("highlight", ctx, move || {
            todo.into_iter()
                .map(|(_, key, text)| {
                    let h = harmonia_syntax::highlight(&text, &path, &key.2);
                    (key, h)
                })
                .collect()
        });
        self.highlight_task = Some(Pending { key: request, task });
    }

    /// Ritira i risultati dei lavori in background.
    pub fn poll(&mut self, ctx: &egui::Context) {
        // Opzioni del diff cambiate nelle impostazioni: si ricalcola il file mostrato.
        let options = crate::prefs::get().diff_options();
        if options != self.diff_options {
            self.diff_options = options;
            if let Some(index) = self.file {
                self.select_file(index, ctx);
            }
        }
        if let Some((generation, result)) = self.commit_task.as_ref().and_then(Task::take) {
            self.commit_task = None;
            if generation == self.generation {
                let has_files = result.as_ref().is_ok_and(|c| !c.files().is_empty());
                self.commit = Some(result);
                if has_files {
                    self.select_file(0, ctx);
                }
            }
        }
        if let Some((generation, result)) = self.refresh_task.as_ref().and_then(Task::take) {
            self.refresh_task = None;
            if generation == self.generation {
                self.apply_refresh(result, ctx);
            }
        }
        if let Some(pending) = &self.diff_task
            && let Some(result) = pending.task.take()
        {
            let key = pending.key;
            self.diff_task = None;
            if Some(key) == self.current_key() {
                let diff = result.map(Arc::new);
                if let (Ok(d), Some(Ok(loaded))) = (&diff, &self.commit) {
                    let (d, change) = (Arc::clone(d), loaded.files()[key.1].clone());
                    let syntax_theme = harmonia_theme::current(ctx).diff.syntax_theme.clone();
                    self.start_highlight(&d, &change, &syntax_theme, ctx);
                }
                self.diff = Some(diff);
            }
        }
        if let Some(pending) = &self.highlight_task
            && let Some(results) = pending.task.take()
        {
            let current = Some(pending.key) == self.current_key();
            self.highlight_task = None;
            for (key, h) in results {
                let h = h.map(Arc::new);
                if current && let (Some(Ok(loaded)), Some(i)) = (&self.commit, self.file) {
                    let change = &loaded.files()[i];
                    if change.old == Some(key.0) {
                        self.highlights.0.clone_from(&h);
                    }
                    if change.new == Some(key.0) {
                        self.highlights.1.clone_from(&h);
                    }
                }
                self.cache.push_back((key, h));
                if self.cache.len() > HIGHLIGHT_CACHE {
                    self.cache.pop_front();
                }
            }
        }
        // Tema cambiato con un diff aperto. Un lavoro alla volta: scorrendo le anteprime dei temi nella palette se
        // ne accumulerebbero.
        if self.highlight_task.is_none()
            && let (Some(Ok(diff)), Some(Ok(loaded)), Some(i)) = (&self.diff, &self.commit, self.file)
        {
            let theme = harmonia_theme::current(ctx);
            if theme.diff.syntax_theme != self.highlights_theme {
                let (diff, change) = (Arc::clone(diff), loaded.files()[i].clone());
                self.start_highlight(&diff, &change, &theme.diff.syntax_theme, ctx);
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let muted = theme.ui.text_muted;
        let loaded = match &self.commit {
            None => {
                pane_note(ui, RichText::new(tr().detail_loading()).color(muted));
                return;
            }
            Some(Err(e)) => {
                pane_note(ui, RichText::new(e.as_str()).color(theme.ui.error));
                return;
            }
            Some(Ok(Loaded::Commit(c))) => Loaded::Commit(Arc::clone(c)),
            Some(Ok(Loaded::Compare(c))) => Loaded::Compare(Arc::clone(c)),
        };
        let names = match &self.subject {
            Some(Subject::Compare { base, target, .. }) => (base.as_str(), target.as_str()),
            _ => ("", ""),
        };

        let mut clicked_file = None;
        let mut reveal = None;
        let detail_meta_panel = crate::layout::left(ui, "detail_meta", 340.0)
            .resizable(true)
            .size_range(crate::layout::side_range(ui.available_width(), 200.0, 700.0, 0.5))
            .frame(
                egui::Frame::new()
                    .fill(theme.ui.panel_bg)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| {
                match &loaded {
                    Loaded::Commit(c) => commit_meta(ui, theme, c),
                    Loaded::Compare(c) => reveal = compare_meta(ui, theme, c, names),
                }
                ui.separator();
                let (clicked, request) = file_list(
                    ui,
                    theme,
                    &self.subject,
                    loaded.files(),
                    self.file,
                    &mut self.files_view,
                    self.repo.work_dir.as_deref(),
                );
                clicked_file = clicked;
                if let Some((index, tab)) = request {
                    self.file_request = file_request(&loaded, &self.subject, index, tab);
                }
            });
        crate::layout::remember_width(ui.ctx(), "detail_meta", &detail_meta_panel);
        if reveal.is_some() {
            self.reveal_request = reveal;
        }
        if let Some(i) = clicked_file
            && Some(i) != self.file
        {
            self.select_file(i, ui.ctx());
        }

        let show_large = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme.ui.window_bg)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| match &self.diff {
                None if self.file.is_some() => {
                    pane_note(ui, RichText::new(tr().detail_computing_diff()).color(muted));
                    false
                }
                None => {
                    pane_note(ui, RichText::new(tr().detail_no_files()).color(muted));
                    false
                }
                Some(Err(e)) => {
                    pane_note(ui, RichText::new(e.as_str()).color(theme.ui.error));
                    false
                }
                Some(Ok(diff)) => diff_view(ui, theme, &self.subject, diff, &self.highlights),
            })
            .inner;
        if show_large && let Some(key) = self.current_key() {
            self.show_large = Some(key);
            self.select_file(key.1, ui.ctx());
        }
    }
}

/// Versione del file da guardare per la history e il blame del file `index`: quella mostrata nel diff. Un file
/// eliminato esiste solo prima della modifica; quelli di uno stash si guardano nel commit su cui è stato fatto.
fn file_request(
    loaded: &Loaded,
    subject: &Option<Subject>,
    index: usize,
    tab: crate::file_view::FileTab,
) -> Option<crate::file_view::FileRequest> {
    let file = loaded.files().get(index)?;
    let (before, after) = match loaded {
        Loaded::Commit(c) => {
            let parent = c.parents.first().copied();
            match subject {
                Some(Subject::Stash(_)) => (parent, None),
                _ => (parent, Some(c.id)),
            }
        }
        Loaded::Compare(c) => {
            let base = c.merge_base.filter(|_| c.from_merge_base).unwrap_or(c.base);
            (Some(base), Some(c.target))
        }
    };
    let (at, path) = match (&file.change, after) {
        (Change::Deleted, _) => (before, &file.path),
        (_, Some(after)) => (Some(after), &file.path),
        (Change::Renamed { from } | Change::Copied { from }, None) => (before, from),
        (_, None) => (before, &file.path),
    };
    Some(crate::file_view::FileRequest {
        path: path.clone(),
        at,
        tab,
    })
}

/// I file non tracciati salvati con `stash -u` stanno nel terzo genitore, un commit senza genitori: tutti i suoi file
/// risultano aggiunti.
fn stash(
    backend: &dyn GitBackend,
    repo: &RepoHandle,
    id: &Oid,
) -> Result<CommitDetail, harmonia_git::GitError> {
    let mut detail = backend.commit(repo, id)?;
    if let Some(untracked) = detail.parents.get(2) {
        let mut extra = backend.commit(repo, untracked)?.files;
        extra.retain(|f| !detail.files.iter().any(|d| d.path == f.path));
        detail.files.append(&mut extra);
        detail.files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(detail)
}

/// Data e ora di una firma nel fuso di chi l'ha scritta: `2 dic 2026 14:30 +0100`.
fn format_signature(s: &Signature) -> String {
    let local = tr().civil_date_time(s.time + i64::from(s.offset_seconds));
    let (sign, off) = if s.offset_seconds < 0 {
        ('-', -s.offset_seconds)
    } else {
        ('+', s.offset_seconds)
    };
    format!("{local} {sign}{:02}{:02}", off / 3600, off % 3600 / 60)
}

fn commit_meta(ui: &mut egui::Ui, theme: &Theme, c: &CommitDetail) {
    let muted = theme.ui.text_muted;
    let (subject, body) = c.message.split_once('\n').unwrap_or((&c.message, ""));
    ui.label(RichText::new(subject.trim()).strong().color(theme.ui.text_strong));
    let body = body.trim();
    if !body.is_empty() {
        // Il corpo può essere lungo: fino a metà del pannello, poi scorre (barra sempre visibile, così si capisce
        // che c'è dell'altro).
        let max_height = (ui.available_height() * 0.5).max(48.0);
        egui::ScrollArea::vertical()
            .id_salt(("message_body", c.id))
            .max_height(max_height)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.label(RichText::new(body).color(theme.ui.text));
            });
    }
    if ui
        .small_button(tr().detail_copy_message())
        .on_hover_text(subject.trim())
        .clicked()
    {
        ui.ctx().copy_text(c.message.trim_end().to_owned());
    }
    ui.add_space(4.0);
    egui::Grid::new("commit_meta")
        .num_columns(2)
        .spacing(vec2(8.0, 2.0))
        .show(ui, |ui| {
            ui.label(RichText::new(tr().detail_sha()).color(muted).small());
            ui.horizontal(|ui| {
                let sha = c.id.to_string();
                ui.label(
                    RichText::new(&sha[..sha.len().min(12)])
                        .monospace()
                        .color(theme.ui.text),
                );
                if ui.small_button(tr().detail_copy()).on_hover_text(&sha).clicked() {
                    ui.ctx().copy_text(sha);
                }
            });
            ui.end_row();
            ui.label(RichText::new(tr().detail_author()).color(muted).small());
            ui.label(RichText::new(format!("{} <{}>", c.author.name, c.author.email)).color(theme.ui.text));
            ui.end_row();
            ui.label(RichText::new(tr().detail_date()).color(muted).small());
            // Ora locale come nelle liste; quella dell'autore, che può essere altrove, al passaggio del mouse.
            ui.label(RichText::new(tr().format_date_time(c.author.time)).color(theme.ui.text))
                .on_hover_text(format!(
                    "{}: {}",
                    tr().detail_author_time(),
                    format_signature(&c.author)
                ));
            ui.end_row();
            if c.committer.name != c.author.name || c.committer.email != c.author.email {
                ui.label(RichText::new(tr().detail_committer()).color(muted).small());
                // Come l'autore, con l'email: può essere solo quella a differire.
                ui.label(
                    RichText::new(format!("{} <{}>", c.committer.name, c.committer.email))
                        .color(theme.ui.text),
                );
                ui.end_row();
            }
            // Dopo un rebase o un amend le due date divergono: le liste mostrano (e ordinano per) questa.
            if c.committer.time != c.author.time {
                ui.label(RichText::new(tr().detail_commit_date()).color(muted).small());
                ui.label(RichText::new(tr().format_date_time(c.committer.time)).color(theme.ui.text))
                    .on_hover_text(tr().help_commit_date());
                ui.end_row();
            }
            ui.label(RichText::new(tr().detail_parents()).color(muted).small())
                .on_hover_text(tr().help_parents());
            let parents: Vec<String> = c.parents.iter().map(|p| p.short(8)).collect();
            ui.label(
                RichText::new(if parents.is_empty() {
                    "—".into()
                } else {
                    parents.join("  ")
                })
                .monospace()
                .color(theme.ui.text),
            );
            ui.end_row();
        });
    if c.parents.len() > 1 {
        ui.label(RichText::new(tr().detail_merge_note()).color(muted).small());
    }
}

/// Intestazione di un confronto: le due revisioni, il punto di divergenza e i commit di ciascun lato.
/// Restituisce il commit cliccato in una delle liste (da mostrare nella history).
fn compare_meta(ui: &mut egui::Ui, theme: &Theme, c: &Comparison, names: (&str, &str)) -> Option<Oid> {
    let muted = theme.ui.text_muted;
    let (base, target) = (
        crate::compare_view::short(names.0),
        crate::compare_view::short(names.1),
    );
    let rev = |ui: &mut egui::Ui, name: &str, id: &Oid| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong().color(theme.ui.text_strong));
            ui.label(RichText::new(id.short(8)).monospace().color(muted))
                .on_hover_text(id.to_string());
        });
    };
    rev(ui, base, &c.base);
    ui.label(crate::icons::Icon::Behind.rich().color(muted));
    rev(ui, target, &c.target);
    ui.add_space(4.0);
    let origin = match (c.from_merge_base, &c.merge_base) {
        (_, None) => tr().compare_no_merge_base().to_owned(),
        (true, Some(m)) => tr().compare_from_merge_base(&m.short(8)),
        (false, Some(m)) => tr().compare_direct(&m.short(8)),
    };
    ui.label(RichText::new(origin).small().color(muted))
        .on_hover_text(tr().help_compare_merge_base());
    if c.truncated {
        ui.label(
            RichText::new(tr().compare_truncated(COMPARE_COMMITS))
                .small()
                .color(theme.ui.warning),
        );
    }
    let mut reveal = None;
    // Due liste e sotto i file: nel pannello ci devono stare tutte.
    let max_height = (ui.available_height() * 0.25).max(48.0);
    for (side, commits, name) in [
        ("only_target", &c.only_target, target),
        ("only_base", &c.only_base, base),
    ] {
        CollapsingHeader::new(
            RichText::new(tr().compare_only_in(name, commits.len()))
                .small()
                .color(theme.ui.text),
        )
        .id_salt(side)
        .default_open(!commits.is_empty() && commits.len() <= 50)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt((side, "commits", names))
                .max_height(max_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for commit in commits {
                        let mut job = LayoutJob::default();
                        job.append(
                            &format!("{} ", commit.id.short(8)),
                            0.0,
                            TextFormat::simple(FontId::monospace(theme.typography.size), muted),
                        );
                        job.append(
                            &commit.summary,
                            0.0,
                            TextFormat::simple(FontId::proportional(theme.typography.size), theme.ui.text),
                        );
                        let response = ui
                            .add(egui::Button::selectable(false, job).truncate())
                            .on_hover_text(format!(
                                "{}\n{} · {}\n\n{}",
                                commit.summary,
                                commit.author,
                                tr().format_date_time(commit.time),
                                tr().compare_show_in_history()
                            ));
                        if response.clicked() {
                            reveal = Some(commit.id);
                        }
                    }
                });
        });
    }
    reveal
}

/// Lista virtualizzata dei file di `subject`; restituisce l'indice cliccato e un'eventuale richiesta di history/blame.
fn file_list(
    ui: &mut egui::Ui,
    theme: &Theme,
    subject: &Option<Subject>,
    files: &[FileChange],
    selected: Option<usize>,
    view: &mut list_nav::View,
    work_dir: Option<&std::path::Path>,
) -> (Option<usize>, Option<(usize, crate::file_view::FileTab)>) {
    ui.label(
        RichText::new(tr().detail_files_header(files.len()))
            .small()
            .strong()
            .color(theme.ui.text_muted),
    );
    if files.is_empty() {
        ui.label(
            RichText::new(tr().compare_no_files())
                .small()
                .color(theme.ui.text_muted),
        );
    }
    let row_h = crate::layout::button_row_height(ui);
    let pitch = row_h + ui.spacing().item_spacing.y;
    let mut clicked = None;
    let mut request = None;
    let mut area = egui::ScrollArea::vertical().id_salt(("detail_files", subject));
    // In un confronto è l'unica lista; sotto la history e il reflog le frecce arrivano qui solo dopo un clic su un file.
    let list = ui.scope_id().with("detail_files_nav");
    let alone = matches!(subject, Some(Subject::Compare { .. }));
    let step = if files.is_empty() {
        None
    } else if alone {
        list_nav::arrow(ui)
    } else {
        list_nav::arrow_secondary(ui, list)
    };
    if let Some(i) = step.and_then(|s| s.target(selected, *view, pitch, files.len())) {
        clicked = Some(i);
        if let Some(offset) = view.offset_to_show(i, pitch) {
            area = area.vertical_scroll_offset(offset);
        }
    }
    let output = area
        .auto_shrink(false)
        .show_rows(ui, row_h, files.len(), |ui, range| {
            for i in range {
                let f = &files[i];
                let color = match f.change {
                    Change::Added | Change::Renamed { .. } | Change::Copied { .. } => theme.status.ok,
                    Change::Deleted => theme.diff.colors.removed_fg,
                    Change::Modified | Change::TypeChange | Change::Untracked => theme.status.dirty,
                };
                let mut job = LayoutJob::default();
                let font = FontId::monospace(theme.typography.size);
                job.append(
                    &format!("{} ", f.change.letter()),
                    0.0,
                    TextFormat::simple(font, color),
                );
                job.append(
                    &f.path.display(),
                    0.0,
                    TextFormat::simple(FontId::proportional(theme.typography.size), theme.ui.text),
                );
                let response = ui.add(egui::Button::selectable(selected == Some(i), job).truncate());
                let mut tip = f.path.display().into_owned();
                if let Change::Renamed { from } | Change::Copied { from } = &f.change {
                    tip = format!("{} → {tip}", from.display());
                }
                let response = response.on_hover_text(tip);
                if response.clicked() {
                    clicked = Some(i);
                    if !alone {
                        list_nav::focus_secondary(ui.ctx(), list);
                    }
                }
                response.context_menu(|ui| {
                    // Un file aggiunto che sta solo nello stash non è mai stato in un commit del branch.
                    let committed = !matches!(subject, Some(Subject::Stash(_))) || f.change != Change::Added;
                    if committed
                        && ui
                            .button(crate::icons::label(
                                crate::icons::Icon::History,
                                tr().detail_file_history(),
                            ))
                            .clicked()
                    {
                        request = Some((i, crate::file_view::FileTab::History));
                        ui.close();
                    }
                    if committed
                        && ui
                            .button(crate::icons::label(crate::icons::Icon::Blame, "Blame"))
                            .clicked()
                    {
                        request = Some((i, crate::file_view::FileTab::Blame));
                        ui.close();
                    }
                    if committed {
                        ui.separator();
                    }
                    crate::file_menu::items(ui, work_dir, &f.path);
                });
            }
        });
    *view = list_nav::View::of(&output);
    (clicked, request)
}

/// Parti cambiate di una riga (`DiffLine::changed`) e il colore con cui evidenziarle.
pub(crate) struct WordChanges<'a> {
    pub ranges: &'a [std::ops::Range<u32>],
    pub background: Color32,
}

impl<'a> WordChanges<'a> {
    pub(crate) fn of(line: &'a DiffLine, theme: &Theme) -> Self {
        let background = match line.kind {
            LineKind::Added => theme.diff.colors.added_word,
            LineKind::Removed => theme.diff.colors.removed_word,
            LineKind::Context => Color32::TRANSPARENT,
        };
        Self {
            ranges: &line.changed,
            background,
        }
    }
}

/// Riga tagliata se lunghissima (file minificati): comporla tutta bloccherebbe l'interfaccia.
pub(crate) fn cut_line(text: &str) -> &str {
    match text.char_indices().nth(MAX_LINE_CHARS) {
        Some((cut, _)) => &text[..cut],
        None => text,
    }
}

/// Testo di una riga con i colori di sintassi e lo sfondo sulle parti cambiate (tab espansi a 4 spazi, riga
/// tagliata se lunghissima).
pub(crate) fn line_job(
    text: &str,
    spans: Option<&[harmonia_syntax::Span]>,
    words: &WordChanges<'_>,
    default: Color32,
    font: &FontId,
) -> LayoutJob {
    let text = cut_line(text);
    // Segmenti di colore (sintassi) che coprono tutta la riga.
    let mut segments: Vec<(usize, usize, Color32)> = Vec::new();
    let mut pos = 0;
    for span in spans.unwrap_or_default() {
        let (start, end) = (span.range.start.min(text.len()), span.range.end.min(text.len()));
        if start < pos || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        segments.push((pos, start, default));
        segments.push((start, end, span.color));
        pos = end;
    }
    segments.push((pos, text.len(), default));

    let changed: Vec<std::ops::Range<usize>> = words
        .ranges
        .iter()
        .map(|r| (r.start as usize).min(text.len())..(r.end as usize).min(text.len()))
        .filter(|r| r.start < r.end && text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
        .collect();

    let mut job = LayoutJob::default();
    let mut push = |range: std::ops::Range<usize>, color: Color32, background: Color32| {
        if range.start < range.end {
            job.append(
                &text[range].replace('\t', "    "),
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color,
                    background,
                    ..TextFormat::default()
                },
            );
        }
    };
    for (start, end, color) in segments {
        let mut p = start;
        for r in changed.iter().filter(|r| r.end > start && r.start < end) {
            let (s, e) = (r.start.max(p), r.end.min(end));
            push(p..s, color, Color32::TRANSPARENT);
            push(s..e, color, words.background);
            p = e;
        }
        push(p..end, color, Color32::TRANSPARENT);
    }
    job
}

fn spans_for<'a>(line: &DiffLine, highlights: &'a Highlights) -> Option<&'a [harmonia_syntax::Span]> {
    let side = |h: &'a Option<Arc<Highlighted>>, no: Option<u32>| {
        let h = h.as_ref()?;
        h.lines
            .get(usize::try_from(no?.checked_sub(1)?).ok()?)
            .map(Vec::as_slice)
    };
    match line.kind {
        LineKind::Removed => side(&highlights.0, line.old_no),
        LineKind::Added => side(&highlights.1, line.new_no),
        LineKind::Context => side(&highlights.1, line.new_no).or_else(|| side(&highlights.0, line.old_no)),
    }
}

/// Messaggio (vuoto, caricamento, errore) in un pannello diff senza margine interno: lo stacca dai bordi
/// come le intestazioni del diff.
pub(crate) fn pane_note(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| ui.label(text));
}

/// Nota per un file oltre [`FileDiff::MAX_BYTES`] con il pulsante per calcolarne comunque il diff: `true` se premuto.
pub(crate) fn too_large_note(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> bool {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.label(text);
            ui.button(tr().detail_show_large())
                .on_hover_text(tr().detail_show_large_help())
                .clicked()
        })
        .inner
}

/// Cifre del numero di riga più alto del diff (almeno 4), per la larghezza delle colonne dei numeri. I numeri crescono:
/// basta l'ultima riga, e l'altro lato se ne scosta al massimo della differenza tra righe aggiunte e tolte.
pub(crate) fn number_digits(rows: &[DiffRow], additions: u32, deletions: u32) -> usize {
    let last = rows.iter().rev().find_map(|r| match r {
        DiffRow::Line(l) => l.old_no.max(l.new_no),
        DiffRow::Hunk(_) => None,
    });
    last.unwrap_or(0)
        .saturating_add(additions.abs_diff(deletions))
        .max(9999)
        .to_string()
        .len()
}

/// Disegna il diff; `true` se l'utente chiede di calcolarlo comunque per un file troppo grande. `source`: da dove viene
/// (il commit, il confronto). Ogni file di ogni `source` ha la sua posizione di scorrimento: con una sola per tutti, un
/// file si aprirebbe a metà perché il precedente era stato scorso.
pub(crate) fn diff_view(
    ui: &mut egui::Ui,
    theme: &Theme,
    source: impl std::hash::Hash + std::fmt::Debug,
    diff: &FileDiff,
    highlights: &Highlights,
) -> bool {
    let muted = theme.ui.text_muted;
    // Senza righe da mostrare (binario, troppo grande, submodule) il file va comunque nominato.
    if !matches!(diff.content, DiffContent::Text { .. }) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            crate::layout::truncated_label(
                ui,
                RichText::new(diff.path.display())
                    .strong()
                    .color(theme.ui.text_strong),
                8.0,
            );
        });
    }
    let (rows, digits) = match &diff.content {
        DiffContent::Text {
            rows,
            additions,
            deletions,
            truncated,
        } => {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                // Un percorso lungo si accorcia: i contatori devono restare in vista.
                crate::layout::truncated_label(
                    ui,
                    RichText::new(diff.path.display())
                        .strong()
                        .color(theme.ui.text_strong),
                    if *truncated { 420.0 } else { 120.0 },
                );
                ui.label(
                    RichText::new(format!("+{additions}"))
                        .monospace()
                        .color(theme.diff.colors.added_fg),
                );
                ui.label(
                    RichText::new(format!("-{deletions}"))
                        .monospace()
                        .color(theme.diff.colors.removed_fg),
                );
                if *truncated {
                    ui.label(
                        RichText::new(tr().detail_truncated(FileDiff::MAX_ROWS)).color(theme.ui.warning),
                    );
                }
            });
            (rows, number_digits(rows, *additions, *deletions))
        }
        DiffContent::Binary { old_size, new_size } => {
            let size = |s: &Option<u64>| s.map_or("—".to_owned(), |n| tr().detail_bytes(n));
            pane_note(
                ui,
                RichText::new(tr().detail_binary(&size(old_size), &size(new_size))).color(muted),
            );
            return false;
        }
        DiffContent::TooLarge { size } => {
            return too_large_note(
                ui,
                RichText::new(tr().detail_too_large(&tr().detail_bytes(*size))).color(muted),
            );
        }
        DiffContent::Submodule { old, new } => {
            let id = |o: &Option<Oid>| o.map_or("—".to_owned(), |o| o.short(10));
            pane_note(
                ui,
                RichText::new(format!("Submodule: {} → {}", id(old), id(new)))
                    .monospace()
                    .color(theme.ui.text),
            );
            return false;
        }
    };
    if rows.is_empty() {
        pane_note(ui, RichText::new(tr().detail_no_content_diff()).color(muted));
        return false;
    }

    let font = FontId::monospace(theme.typography.size);
    let row_h = (theme.typography.size * theme.typography.line_height + 2.0).round();
    #[allow(clippy::cast_precision_loss)]
    let num_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * digits as f32;
    // Colonne: [n. vecchio] 8 [n. nuovo] 8 | 8 [segno] 8 [testo]
    let old_right = num_w + 8.0;
    let new_right = old_right + 8.0 + num_w;
    let separator = new_right + 8.0;
    let sign_x = separator + 12.0;
    let gutter_w = sign_x + 12.0;

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both()
            .id_salt(("diff", source, &diff.path))
            .auto_shrink(false)
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                // Prima si impaginano le righe visibili: tutte prendono la larghezza della più lunga, così lo
                // sfondo arriva fino in fondo anche scorrendo in orizzontale.
                let laid: Vec<_> = rows[range]
                    .iter()
                    .map(|row| {
                        let (bg, job, sign, nums) = match row {
                            DiffRow::Hunk(header) => {
                                let mut job = LayoutJob::default();
                                job.append(header, 0.0, TextFormat::simple(font.clone(), muted));
                                (theme.ui.code_bg, job, ' ', (None, None))
                            }
                            DiffRow::Line(line) => {
                                let (bg, sign) = match line.kind {
                                    LineKind::Added => (theme.diff.colors.added_bg, '+'),
                                    LineKind::Removed => (theme.diff.colors.removed_bg, '-'),
                                    LineKind::Context => (Color32::TRANSPARENT, ' '),
                                };
                                let job = line_job(
                                    &line.text,
                                    spans_for(line, highlights),
                                    &WordChanges::of(line, theme),
                                    theme.ui.text,
                                    &font,
                                );
                                (bg, job, sign, (line.old_no, line.new_no))
                            }
                        };
                        (bg, ui.fonts_mut(|f| f.layout_job(job)), sign, nums)
                    })
                    .collect();
                let widest = laid.iter().map(|(_, g, ..)| g.size().x).fold(0.0, f32::max);
                let width = (gutter_w + 8.0 + widest).max(ui.available_width());
                for (bg, galley, sign, nums) in laid {
                    let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 0.0, bg);
                    let cy = rect.center().y;
                    let num = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                    painter.text(
                        egui::pos2(rect.left() + old_right, cy),
                        egui::Align2::RIGHT_CENTER,
                        num(nums.0),
                        font.clone(),
                        muted,
                    );
                    painter.text(
                        egui::pos2(rect.left() + new_right, cy),
                        egui::Align2::RIGHT_CENTER,
                        num(nums.1),
                        font.clone(),
                        muted,
                    );
                    let sign_color = match sign {
                        '+' => theme.diff.colors.added_fg,
                        '-' => theme.diff.colors.removed_fg,
                        _ => muted,
                    };
                    painter.text(
                        egui::pos2(rect.left() + sign_x, cy),
                        egui::Align2::CENTER_CENTER,
                        sign,
                        font.clone(),
                        sign_color,
                    );
                    painter.vline(
                        rect.left() + separator,
                        rect.y_range(),
                        Stroke::new(1.0, theme.ui.border),
                    );
                    let text_pos = egui::pos2(rect.left() + gutter_w, cy - galley.size().y / 2.0);
                    painter.galley(text_pos, galley, theme.ui.text);
                }
            });
    });
    false
}
