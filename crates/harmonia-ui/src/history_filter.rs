//! Filtri della history di un repo: messaggio o SHA, autore, branch, percorso.
//!
//! - **Branch**: la history si ricarica partendo solo da quel branch, quindi il grafo resta valido.
//! - **Testo e autore**: si confrontano le righe già in memoria, a blocchi con un tetto di tempo per frame, così
//!   anche 100k+ commit non bloccano la UI; le righe che arrivano dal caricamento si aggiungono man mano.
//! - **Percorso**: un `git log --all -- percorso` in background dà l'insieme dei commit che lo toccano.
//!
//! Con testo, autore o percorso i commit mostrati non sono consecutivi e il grafo viene nascosto.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use harmonia_core::Oid;
use harmonia_core::history::History;
use harmonia_core::repo::{Cancel, RepoHandle};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::icons::Icon;
use crate::task::Task;
use crate::text_menu::TextMenuExt;

/// Tempo massimo per frame dedicato al confronto delle righe.
const FRAME_BUDGET: Duration = Duration::from_millis(4);
/// Ogni quante righe si controlla il tempo.
const CHUNK: usize = 2048;

#[derive(Debug, Default)]
pub(crate) struct HistoryFilter {
    /// Parole da cercare nel messaggio (tutte), oppure inizio dello SHA.
    text: String,
    author: Option<String>,
    /// Revisione da cui partire; `None`: tutti i ref.
    branch: Option<String>,
    /// Percorso nel campo di testo; si applica con Invio o uscendo dal campo.
    path_input: String,
    path: String,
    path_hits: PathHits,
    /// Nuova ricerca dei commit del percorso dopo un ricaricamento: finché non arriva valgono quelli di prima.
    path_refresh: Option<PathSearch>,
    /// `path_refresh` è arrivata e ha cambiato i commit del percorso.
    path_refreshed: bool,
    /// Righe (indici in [`History::rows`]) che passano i filtri, in ordine.
    rows: Vec<u32>,
    /// Righe della history già confrontate.
    scanned: usize,
    /// Criteri con cui sono state calcolate `rows`: se cambiano si riparte da capo. `None` (history ricaricata,
    /// commit del percorso arrivati) obbliga a ripartire.
    key: Option<Key>,
    /// Il branch è cambiato: la history va ricaricata.
    branch_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    text: String,
    author: Option<String>,
    path: String,
}

#[derive(Debug, Default)]
enum PathHits {
    #[default]
    None,
    Pending(PathSearch),
    Ready(HashSet<Oid>),
    Failed(String),
}

#[derive(Debug)]
struct PathSearch {
    task: Task<Result<HashSet<Oid>, String>>,
    cancel: Cancel,
}

impl Drop for PathSearch {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Cosa è cambiato nella barra dei filtri.
#[derive(Debug, Default)]
pub(crate) struct BarOutcome {
    /// Il percorso è stato confermato: va cercato.
    pub path_submitted: bool,
}

impl HistoryFilter {
    /// Filtra le righe (testo, autore o percorso): lista senza grafo.
    pub fn filters_rows(&self) -> bool {
        !self.text.trim().is_empty() || self.author.is_some() || !self.path.is_empty()
    }

    pub fn is_active(&self) -> bool {
        self.filters_rows() || self.branch.is_some()
    }

    pub fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// Ritira la richiesta di ricaricare la history per un cambio di branch.
    pub fn take_branch_changed(&mut self) -> bool {
        std::mem::take(&mut self.branch_changed)
    }

    /// Indici delle righe da mostrare, se si filtrano le righe.
    pub fn rows(&self) -> Option<&[u32]> {
        self.filters_rows().then_some(self.rows.as_slice())
    }

    /// Il confronto non ha ancora visto tutte le righe (o aspetta i commit del percorso).
    pub fn is_scanning(&self, h: &History) -> bool {
        self.filters_rows() && (matches!(self.path_hits, PathHits::Pending(_)) || self.scanned < h.len())
    }

    /// Toglie tutti i filtri. Se c'era un branch la history va ricaricata.
    pub fn clear(&mut self) {
        let had_branch = self.branch.is_some();
        *self = Self {
            branch_changed: had_branch,
            ..Self::default()
        };
    }

    /// La history è stata sostituita: le righe vanno riconfrontate da capo.
    pub fn rescan(&mut self) {
        self.key = None;
    }

    /// La history si sta ricaricando: si ricercano i commit del percorso (ce ne possono essere di nuovi), senza
    /// togliere di vista quelli già trovati.
    pub fn refresh_path(&mut self, backend: &Arc<dyn GitBackend>, repo: &RepoHandle, ctx: &egui::Context) {
        if self.path.is_empty() {
            return;
        }
        if matches!(self.path_hits, PathHits::Ready(_)) {
            self.path_refresh = Some(self.search_path(backend, repo, ctx));
        } else {
            self.start_path_search(backend, repo, ctx);
        }
    }

    /// `true` una volta sola dopo che la ricerca di [`Self::refresh_path`] ha cambiato le righe da mostrare.
    pub fn take_path_refreshed(&mut self) -> bool {
        std::mem::take(&mut self.path_refreshed)
    }

    pub fn start_path_search(
        &mut self,
        backend: &Arc<dyn GitBackend>,
        repo: &RepoHandle,
        ctx: &egui::Context,
    ) {
        self.key = None;
        self.path_refresh = None;
        self.path_hits = if self.path.is_empty() {
            PathHits::None
        } else {
            PathHits::Pending(self.search_path(backend, repo, ctx))
        };
    }

    fn search_path(
        &self,
        backend: &Arc<dyn GitBackend>,
        repo: &RepoHandle,
        ctx: &egui::Context,
    ) -> PathSearch {
        let cancel = Cancel::default();
        let (backend, repo, path, c) = (
            Arc::clone(backend),
            repo.clone(),
            self.path.clone(),
            cancel.clone(),
        );
        let task = Task::spawn("history-path-filter", ctx, move || {
            backend
                .commits_touching(&repo, &path, &c)
                .map(|ids| ids.into_iter().collect())
                .map_err(|e| e.to_string())
        });
        PathSearch { task, cancel }
    }

    /// Ritira i commit del percorso e confronta le righe nuove, entro il tempo del frame. Restituisce `true` se
    /// resta lavoro per i frame successivi.
    pub fn update(&mut self, h: &History) -> bool {
        if let PathHits::Pending(search) = &self.path_hits
            && let Some(result) = search.task.take()
        {
            self.path_hits = match result {
                Ok(hits) => PathHits::Ready(hits),
                Err(e) => PathHits::Failed(e),
            };
            self.key = None;
        }
        if let Some(result) = self.path_refresh.as_ref().and_then(|s| s.task.take()) {
            self.path_refresh = None;
            match result {
                Ok(hits) if matches!(&self.path_hits, PathHits::Ready(old) if *old == hits) => {}
                Ok(hits) => {
                    self.path_hits = PathHits::Ready(hits);
                    self.key = None;
                    self.path_refreshed = true;
                }
                Err(e) => {
                    self.path_hits = PathHits::Failed(e);
                    self.key = None;
                }
            }
        }
        if !self.filters_rows() {
            return false;
        }
        let key = Key {
            text: self.text.trim().to_owned(),
            author: self.author.clone(),
            path: self.path.clone(),
        };
        if self.key.as_ref() != Some(&key) {
            self.rows.clear();
            self.scanned = 0;
            self.key = Some(key);
        }
        // Le righe non si accorciano mai durante un caricamento; se succede (history nuova) si riparte.
        if self.scanned > h.len() {
            self.rows.clear();
            self.scanned = 0;
        }
        let hits = match &self.path_hits {
            PathHits::Pending(_) => return true,
            PathHits::Failed(_) => {
                self.scanned = h.len();
                return false;
            }
            PathHits::Ready(hits) => Some(hits),
            PathHits::None => None,
        };
        let author = match &self.author {
            Some(name) => match h.authors.iter().position(|a| **a == **name) {
                #[allow(clippy::cast_possible_truncation)]
                Some(i) => Some(i as u32),
                // Autore non (ancora) presente: nessuna riga finora.
                None => {
                    self.scanned = h.len();
                    return false;
                }
            },
            None => None,
        };
        let text = TextMatcher::new(&self.text);
        let started = Instant::now();
        while self.scanned < h.len() {
            let end = (self.scanned + CHUNK).min(h.len());
            for (i, row) in h.rows[self.scanned..end].iter().enumerate() {
                let ok = author.is_none_or(|a| row.author == a)
                    && hits.is_none_or(|hits| hits.contains(&row.id))
                    && text.matches(&row.summary, &row.id);
                if ok {
                    #[allow(clippy::cast_possible_truncation)]
                    self.rows.push((self.scanned + i) as u32);
                }
            }
            self.scanned = end;
            if started.elapsed() >= FRAME_BUDGET {
                break;
            }
        }
        self.scanned < h.len()
    }

    /// Barra dei filtri sopra la lista.
    pub fn bar(&mut self, ui: &mut egui::Ui, theme: &Theme, h: &History) -> BarOutcome {
        let mut out = BarOutcome::default();
        ui.horizontal_wrapped(|ui| {
            if Icon::Search.is_shown() {
                ui.label(Icon::Search.rich().color(theme.ui.text_muted));
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .hint_text(tr().hist_filter_text_hint())
                    .desired_width(220.0),
            )
            .text_menu()
            .on_hover_text(tr().hist_filter_text_help());

            let author_text = self.author.as_deref().unwrap_or(tr().hist_filter_all_authors());
            egui::ComboBox::from_id_salt("hist_filter_author")
                .selected_text(author_text)
                .width(150.0)
                .height(320.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.author, None, tr().hist_filter_all_authors());
                    let mut authors: Vec<&str> = h.authors.iter().map(|a| &**a).collect();
                    authors.sort_unstable_by_key(|a| a.to_lowercase());
                    for a in authors {
                        ui.selectable_value(&mut self.author, Some(a.to_owned()), a);
                    }
                });

            let branch_text = match self.branch.as_deref() {
                None => tr().hist_filter_all_branches(),
                Some("HEAD") => tr().hist_filter_head(),
                Some(b) => b,
            };
            let before = self.branch.clone();
            egui::ComboBox::from_id_salt("hist_filter_branch")
                .selected_text(branch_text)
                .width(150.0)
                .height(320.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.branch, None, tr().hist_filter_all_branches());
                    ui.selectable_value(&mut self.branch, Some("HEAD".to_owned()), tr().hist_filter_head());
                    for name in branch_names(h) {
                        ui.selectable_value(&mut self.branch, Some(name.clone()), name);
                    }
                })
                .response
                .on_hover_text(tr().hist_filter_branch_help());
            if self.branch != before {
                self.branch_changed = true;
            }

            let path = ui
                .add(
                    egui::TextEdit::singleline(&mut self.path_input)
                        .hint_text(tr().hist_filter_path_hint())
                        .desired_width(200.0),
                )
                .text_menu()
                .on_hover_text(tr().hist_filter_path_help());
            let input = self
                .path_input
                .trim()
                .trim_matches(['/', '\\'])
                .replace('\\', "/");
            // Invio dopo una ricerca fallita: si riprova con lo stesso percorso.
            let retry = matches!(self.path_hits, PathHits::Failed(_))
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if path.lost_focus() && (input != self.path || retry) {
                self.path = input;
                out.path_submitted = true;
            }
            match &self.path_hits {
                PathHits::Pending(_) => {
                    ui.spinner().on_hover_text(tr().hist_filter_path_searching());
                }
                PathHits::Failed(e) => {
                    ui.colored_label(theme.ui.error, tr().hist_filter_path_failed())
                        .on_hover_text(e.as_str());
                }
                _ => {}
            }

            if self.is_active() && ui.button(tr().hist_filter_clear()).clicked() {
                let path_was_set = !self.path.is_empty();
                self.clear();
                out.path_submitted = path_was_set;
            }
            if self.filters_rows() {
                ui.label(
                    egui::RichText::new(tr().hist_filter_no_graph())
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
        });
        out
    }
}

/// Nomi dei branch locali e remoti presenti nelle etichette della history, ordinati.
fn branch_names(h: &History) -> Vec<String> {
    use harmonia_core::RefKind;
    let mut names: Vec<(bool, String)> = h
        .refs
        .values()
        .flatten()
        .filter_map(|l| match l.kind {
            RefKind::LocalBranch => Some((false, l.name.clone())),
            RefKind::RemoteBranch => Some((true, l.name.clone())),
            _ => None,
        })
        .collect();
    names.sort();
    names.dedup();
    names.into_iter().map(|(_, n)| n).collect()
}

/// Confronto del testo del filtro: tutte le parole nel messaggio (senza distinzione di maiuscole), oppure inizio
/// dello SHA (almeno 4 cifre esadecimali, una sola parola).
struct TextMatcher {
    words: Vec<String>,
    /// Cifre esadecimali dello SHA, una per elemento.
    sha: Option<Vec<u8>>,
}

impl TextMatcher {
    fn new(text: &str) -> Self {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let sha = match words.as_slice() {
            [w] if w.len() >= 4 && w.len() <= 64 => w
                .chars()
                .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
                .collect(),
            _ => None,
        };
        Self { words, sha }
    }

    fn matches(&self, summary: &str, id: &Oid) -> bool {
        if self.words.is_empty() {
            return true;
        }
        if let Some(sha) = &self.sha
            && sha_prefix(id, sha)
        {
            return true;
        }
        self.words.iter().all(|w| contains_ci(summary, w))
    }
}

fn sha_prefix(id: &Oid, nibbles: &[u8]) -> bool {
    let bytes = id.as_bytes();
    nibbles.iter().enumerate().all(|(i, &n)| {
        bytes
            .get(i / 2)
            .is_some_and(|b| if i % 2 == 0 { b >> 4 } else { b & 0x0f } == n)
    })
}

/// `hay` contiene `needle` (già in minuscolo), senza distinzione di maiuscole. Senza allocazioni se `needle` è
/// ASCII, il caso comune.
fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle.as_bytes());
        n.is_empty() || h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
    } else {
        hay.to_lowercase().contains(needle)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use harmonia_core::history::CommitInput;

    use super::*;

    fn oid(first: u8) -> Oid {
        let mut bytes = [0x11u8; 20];
        bytes[0] = first;
        Oid::from_bytes(&bytes).unwrap()
    }

    fn history(rows: &[(u8, &str, &str)]) -> History {
        let mut h = History::default();
        for &(id, author, summary) in rows {
            h.push(CommitInput {
                id: oid(id),
                parents: Vec::new(),
                author: author.into(),
                time: 0,
                summary: summary.into(),
            });
        }
        h
    }

    /// Esegue il confronto fino in fondo, come farebbero i frame successivi.
    fn finish(f: &mut HistoryFilter, h: &History) -> Vec<u32> {
        while f.update(h) {}
        f.rows().unwrap().to_vec()
    }

    #[test]
    fn text_matches_all_words_case_insensitively_or_a_sha_prefix() {
        let id = oid(0xab);
        let m = TextMatcher::new("fix LOGIN");
        assert!(m.matches("Fix the login page", &id));
        assert!(!m.matches("Fix the logout page", &id), "tutte le parole");
        assert!(TextMatcher::new("perché").matches("Perché sì", &id));
        assert!(
            TextMatcher::new("ÈCCO").matches("ècco fatto", &id),
            "maiuscole fuori dall'ASCII"
        );
        assert!(TextMatcher::new("ab11").matches("altro", &id), "inizio dello SHA");
        assert!(TextMatcher::new("AB111").matches("altro", &id));
        assert!(!TextMatcher::new("ab12").matches("altro", &id));
        assert!(!TextMatcher::new("ab1").matches("altro", &id), "almeno 4 cifre");
        assert!(TextMatcher::new("").matches("qualunque", &id));
    }

    #[test]
    fn rows_follow_criteria_and_streamed_commits() {
        let mut h = history(&[
            (1, "Ada", "Fix login"),
            (2, "Bob", "Add login form"),
            (3, "Ada", "Docs"),
        ]);
        let mut f = HistoryFilter::default();
        assert!(!f.filters_rows() && f.rows().is_none());

        f.text = "login".into();
        assert_eq!(finish(&mut f, &h), [0, 1]);
        f.author = Some("Ada".into());
        assert_eq!(finish(&mut f, &h), [0], "criteri cambiati: si riparte");

        // Commit in arrivo dal caricamento: confrontati solo quelli nuovi, in coda.
        h.push(CommitInput {
            id: oid(4),
            parents: Vec::new(),
            author: "Ada".into(),
            time: 0,
            summary: "Login again".into(),
        });
        assert_eq!(finish(&mut f, &h), [0, 3]);

        f.author = Some("Nessuno".into());
        assert!(finish(&mut f, &h).is_empty(), "autore assente");
        f.author = None;
        f.text = "  ".into();
        assert!(!f.filters_rows(), "solo spazi: nessun filtro");
    }

    #[test]
    fn path_hits_restrict_rows_and_a_failed_search_shows_nothing() {
        let h = history(&[(1, "Ada", "a"), (2, "Ada", "b"), (3, "Ada", "c")]);
        let mut f = HistoryFilter {
            path: "src".into(),
            path_hits: PathHits::Ready([oid(1), oid(3)].into_iter().collect()),
            ..HistoryFilter::default()
        };
        assert_eq!(finish(&mut f, &h), [0, 2]);
        f.path_hits = PathHits::Failed("errore".into());
        f.key = None;
        assert!(finish(&mut f, &h).is_empty());
        assert!(!f.is_scanning(&h));
    }

    #[test]
    fn large_histories_are_scanned_across_frames() {
        let rows: Vec<(u8, &str, &str)> = (0..200_000u32)
            .map(|i| {
                (
                    u8::try_from(i % 251).unwrap(),
                    "Ada",
                    if i % 2 == 0 { "pari" } else { "dispari" },
                )
            })
            .collect();
        let h = history(&rows);
        let mut f = HistoryFilter {
            text: "dispari".into(),
            ..HistoryFilter::default()
        };
        assert_eq!(finish(&mut f, &h).len(), 100_000);
        assert!(f.rows().unwrap().windows(2).all(|w| w[0] < w[1]), "in ordine");
    }

    #[test]
    fn clearing_asks_for_a_reload_only_with_a_branch() {
        let mut f = HistoryFilter {
            text: "x".into(),
            ..HistoryFilter::default()
        };
        f.clear();
        assert!(!f.take_branch_changed() && !f.is_active());
        f.branch = Some("main".into());
        f.clear();
        assert!(f.take_branch_changed());
        assert!(!f.take_branch_changed(), "ritirata una volta sola");
    }
}
