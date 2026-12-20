//! Pannello con il diff di un file di un commit, usato dal dettaglio dei commit e dalla history di un file.
//!
//! Due passi in background, ognuno mostrato appena pronto: diff → colori di sintassi. I risultati arrivati tardi
//! (scelta cambiata nel frattempo) si scartano. I colori hanno una cache per blob e tema di sintassi: tornare su un
//! file già visto è immediato.

use std::collections::VecDeque;
use std::sync::Arc;

use egui::RichText;
use harmonia_core::Oid;
use harmonia_core::diff::{DiffContent, DiffOptions, FileBytes, FileDiff};
use harmonia_core::repo::RepoHandle;
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_syntax::Highlighted;
use harmonia_theme::Theme;

use crate::detail_view::{diff_view, pane_note, path_title};
use crate::preview::{FilePreview, Kind};
use crate::task::Task;

/// Risultati di highlighting tenuti in memoria (blob × nome del file × tema di sintassi).
const HIGHLIGHT_CACHE: usize = 32;

/// Blob, nome del file (decide il linguaggio: lo stesso contenuto può avere nomi diversi) e tema di sintassi.
type HighlightKey = (Oid, String, String);
/// Colori dei due lati, vecchio e nuovo.
pub(crate) type Highlights = (Option<Arc<Highlighted>>, Option<Arc<Highlighted>>);
/// Esito di un lavoro di highlighting: un risultato per lato mancante in cache.
type HighlightResults = Vec<(HighlightKey, Option<Highlighted>)>;
/// Blob dei due lati del diff, vecchio e nuovo.
type Blobs = [Option<Oid>; 2];
type Computed = Result<(FileDiff, Blobs), String>;

/// `K` identifica il diff mostrato: un risultato con una chiave diversa da quella corrente si scarta.
#[derive(Debug)]
pub struct DiffPane<K> {
    backend: Arc<dyn GitBackend>,
    repo: RepoHandle,
    current: Option<K>,
    diff: Option<Result<Arc<FileDiff>, String>>,
    /// Blob di `diff`.
    blobs: Blobs,
    diff_task: Option<(K, Task<Computed>)>,
    highlights: Highlights,
    /// Tema di sintassi di `highlights`: se l'app ne usa un altro i colori vanno ricalcolati.
    highlights_theme: String,
    highlight_task: Option<(K, Task<HighlightResults>)>,
    cache: VecDeque<(HighlightKey, Option<Arc<Highlighted>>)>,
    options: DiffOptions,
    /// Diff chiesto nonostante la dimensione del file.
    show_large: Option<K>,
    /// Anteprima del file mostrato, se non è testo e [`Kind::of`] lo riconosce.
    preview: FilePreview<Blobs>,
}

impl<K: Copy + PartialEq> DiffPane<K> {
    pub fn new(backend: Arc<dyn GitBackend>, repo: RepoHandle) -> Self {
        Self {
            backend,
            repo,
            current: None,
            diff: None,
            blobs: [None, None],
            diff_task: None,
            highlights: (None, None),
            highlights_theme: String::new(),
            highlight_task: None,
            cache: VecDeque::new(),
            options: crate::prefs::get().diff_options(),
            show_large: None,
            preview: FilePreview::default(),
        }
    }

    /// Non mostra più niente.
    pub fn clear(&mut self) {
        self.current = None;
        self.diff = None;
        self.diff_task = None;
        self.highlights = (None, None);
        self.highlight_task = None;
        self.preview.clear();
    }

    /// Mostra il diff `key`, calcolato da `compute` in background.
    pub fn request(
        &mut self,
        key: K,
        ctx: &egui::Context,
        compute: impl FnOnce(&DiffOptions) -> Computed + Send + 'static,
    ) {
        self.clear();
        self.current = Some(key);
        let options = DiffOptions {
            ignore_size_limit: self.show_large == Some(key),
            ..self.options
        };
        let task = Task::spawn("file-diff", ctx, move || compute(&options));
        self.diff_task = Some((key, task));
    }

    /// Ritira i risultati dei lavori in background. `Some`: le opzioni del diff sono cambiate nelle impostazioni e
    /// quello mostrato va richiesto di nuovo.
    #[must_use]
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<K> {
        let options = crate::prefs::get().diff_options();
        if options != self.options {
            self.options = options;
            if self.current.is_some() {
                return self.current;
            }
        }
        if let Some((key, task)) = &self.diff_task
            && let Some(result) = task.take()
        {
            let current = Some(*key) == self.current;
            self.diff_task = None;
            if current {
                self.diff = Some(result.map(|(diff, blobs)| {
                    self.blobs = blobs;
                    Arc::new(diff)
                }));
                self.start_highlight(ctx);
            }
        }
        if let Some((key, task)) = &self.highlight_task
            && let Some(results) = task.take()
        {
            let current = Some(*key) == self.current;
            self.highlight_task = None;
            for (key, h) in results {
                let h = h.map(Arc::new);
                if current {
                    if self.blobs[0] == Some(key.0) {
                        self.highlights.0.clone_from(&h);
                    }
                    if self.blobs[1] == Some(key.0) {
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
            && matches!(self.diff, Some(Ok(_)))
            && harmonia_theme::current(ctx).diff.syntax_theme != self.highlights_theme
        {
            self.start_highlight(ctx);
        }
        None
    }

    fn cached(&self, key: &HighlightKey) -> Option<Option<Arc<Highlighted>>> {
        self.cache.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    /// Colora i due lati del diff mostrato: subito quelli in cache, gli altri in background.
    fn start_highlight(&mut self, ctx: &egui::Context) {
        let (Some(current), Some(Ok(diff))) = (self.current, &self.diff) else {
            return;
        };
        let syntax_theme = harmonia_theme::current(ctx).diff.syntax_theme.clone();
        let path = diff.path.display().into_owned();
        let name = diff.path.file_name().into_owned();
        let texts = [diff.old_text.clone(), diff.new_text.clone()];
        let mut todo = Vec::new();
        let mut results: [Option<Arc<Highlighted>>; 2] = [None, None];
        for (i, (blob, text)) in self.blobs.into_iter().zip(texts).enumerate() {
            let (Some(blob), Some(text)) = (blob, text) else {
                continue;
            };
            let key = (blob, name.clone(), syntax_theme.clone());
            match self.cached(&key) {
                Some(hit) => results[i] = hit,
                None => todo.push((key, text)),
            }
        }
        self.highlights_theme = syntax_theme;
        let [old, new] = results;
        self.highlights = (old, new);
        if todo.is_empty() {
            return;
        }
        let task = Task::spawn("highlight", ctx, move || {
            todo.into_iter()
                .map(|(key, text)| {
                    let h = harmonia_syntax::highlight(&text, &path, &key.2);
                    (key, h)
                })
                .collect()
        });
        self.highlight_task = Some((current, task));
    }

    /// Disegna il pannello nello spazio rimasto; senza un diff da mostrare c'è `empty`. `source`: vedi [`diff_view`].
    /// `Some`: l'utente vuole il diff nonostante la dimensione del file, va richiesto di nuovo.
    #[must_use]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        source: impl std::hash::Hash + std::fmt::Debug,
        empty: &str,
    ) -> Option<K> {
        let muted = theme.ui.text_muted;
        let note = |ui: &mut egui::Ui, text: &str, color| {
            pane_note(ui, RichText::new(text).color(color));
            false
        };
        let show_large = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme.ui.window_bg))
            .show(ui, |ui| match &self.diff {
                None if self.current.is_some() => note(ui, tr().detail_computing_diff(), muted),
                None => note(ui, empty, muted),
                Some(Err(e)) => note(ui, e, theme.ui.error),
                Some(Ok(diff)) => {
                    let kind = Kind::of(&diff.path);
                    let text = matches!(diff.content, DiffContent::Text { .. });
                    let show_large = if text && kind.is_some_and(Kind::replaces_text) {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            path_title(ui, theme, &diff.path, 8.0);
                        });
                        false
                    } else {
                        diff_view(ui, theme, source, diff, &self.highlights)
                    };
                    let binary = matches!(diff.content, DiffContent::Binary { .. });
                    if let Some(kind) = kind.filter(|k| binary || (text && k.replaces_text())) {
                        let (backend, repo, blobs) = (&self.backend, &self.repo, self.blobs);
                        self.preview.show(ui, theme, blobs, kind, || {
                            let (backend, repo) = (Arc::clone(backend), repo.clone());
                            move |max| {
                                let read = |id: Option<Oid>| match id {
                                    Some(id) => backend.blob_bytes(&repo, &id, max),
                                    None => Ok(FileBytes::Missing),
                                };
                                Ok([read(blobs[0])?, read(blobs[1])?])
                            }
                        });
                    }
                    show_large
                }
            })
            .inner;
        if !show_large {
            return None;
        }
        self.show_large = self.current;
        self.current
    }
}
