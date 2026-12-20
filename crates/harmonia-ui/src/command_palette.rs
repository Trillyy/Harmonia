//! Command palette (PLAN.md §5): tutte le azioni dell'app cercabili per nome, con ricerca "fuzzy".
//!
//! L'elenco lo costruisce l'app all'apertura, solo con i comandi eseguibili nel contesto corrente; la palette
//! filtra, ordina e restituisce il comando scelto. Selezionare un tema ne mostra l'anteprima su tutta l'app.

use egui::{Key, Modifiers, RichText, Sense};
use harmonia_i18n::tr;
use harmonia_theme::{Theme, ThemeKind};
use harmonia_workspace::{RepoEntry, WorkspaceId};

use crate::bulk_dialog::BulkKind;
use crate::shortcuts::Action;
use crate::widgets::text_field;

/// Righe visibili senza scorrere.
const VISIBLE_ROWS: usize = 12;
/// Comandi recenti mostrati per primi a ricerca vuota.
const MAX_RECENT: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Action(Action),
    Bulk(BulkKind),
    Workspace(WorkspaceId),
    Repo(WorkspaceId, RepoEntry),
    RecentRepo(std::path::PathBuf),
    /// Repo singolo della barra laterale.
    SingleRepo(std::path::PathBuf),
    Theme {
        id: String,
        kind: ThemeKind,
    },
    ShortcutWindow,
    ThemeEditor,
    ThemesFolder,
    FontsFolder,
    Settings,
    OpenRepoDialog,
    CloneDialog,
    Panel(crate::workspace_panel::PanelRequest),
    WorkspaceTheme(WorkspaceId, Option<String>),
    WorkspaceIdentity(WorkspaceId),
    ForgetWorkspaceIdentity(WorkspaceId),
    Mode(harmonia_store::ThemeMode),
    Zoom(crate::menu_bar::Zoom),
    NewBranch,
    NewTag,
    AddRemote,
    FetchRemote(String),
    Compare,
    EditGitignore,
    ApplyPatch,
    OpenRepoFolder,
    /// Terminale esterno nella cartella di un repository o di un workspace.
    OpenTerminal(crate::terminal::TerminalTarget),
    /// Comando personalizzato da lanciare nel repository aperto.
    Run(harmonia_workspace::CustomCommand),
    /// Finestra per lanciare un comando scritto al momento nel repository aperto.
    RunFree,
    /// Finestra di comandi e variabili di un workspace o di un repository.
    EditTools(crate::tools_window::Target),
    /// «Esegui comando» di massa con questo comando già scritto.
    RunOnAll(String),
    OpenLogs,
    CheckUpdates,
    About,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub command: Command,
    /// Testo cercato e mostrato, con la categoria davanti ("Tema: Nord").
    pub label: String,
    /// Scorciatoia o informazione secondaria, a destra.
    pub hint: String,
}

impl Item {
    pub fn new(command: Command, label: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            command,
            label: label.into(),
            hint: hint.into(),
        }
    }
}

/// Esito della palette in questo frame.
#[derive(Debug)]
pub enum Outcome {
    /// Comando scelto, con la sua etichetta (per i recenti).
    Run(Command, String),
    Closed,
}

#[derive(Debug)]
pub struct CommandPalette {
    items: Vec<Item>,
    query: String,
    /// Indici in `items`, nell'ordine mostrato.
    matches: Vec<usize>,
    selected: usize,
    /// La selezione è cambiata da tastiera: la lista va fatta scorrere fino a lei.
    scroll_to_selected: bool,
    /// Scorrimento della lista all'ultimo frame.
    scroll_offset: f32,
    focus_requested: bool,
}

impl CommandPalette {
    /// `recent`: etichette dei comandi usati di recente, dal più recente.
    pub fn new(mut items: Vec<Item>, recent: &[String]) -> Self {
        // A ricerca vuota i recenti vanno in cima; l'ordinamento stabile tiene l'ordine dato per gli altri.
        items.sort_by_key(|i| recent.iter().position(|r| *r == i.label).unwrap_or(usize::MAX));
        let mut palette = Self {
            items,
            query: String::new(),
            matches: Vec::new(),
            selected: 0,
            scroll_to_selected: false,
            scroll_offset: 0.0,
            focus_requested: false,
        };
        palette.refilter();
        palette
    }

    pub fn set_query(&mut self, query: &str) {
        query.clone_into(&mut self.query);
        self.refilter();
    }

    fn refilter(&mut self) {
        self.matches = filter(&self.items, &self.query);
        self.selected = 0;
        self.scroll_to_selected = true;
    }

    fn selected_item(&self) -> Option<&Item> {
        self.matches.get(self.selected).map(|&i| &self.items[i])
    }

    /// Tema da mostrare in anteprima: quello selezionato, se la selezione è un tema.
    pub fn preview_theme(&self) -> Option<&str> {
        match &self.selected_item()?.command {
            Command::Theme { id, .. } => Some(id),
            _ => None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> Option<Outcome> {
        // Tasti di navigazione consumati prima del campo di testo.
        let (up, down, page_up, page_down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::PageUp),
                i.consume_key(Modifiers::NONE, Key::PageDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        let last = self.matches.len().saturating_sub(1);
        let before = self.selected;
        if up {
            self.selected = self.selected.checked_sub(1).unwrap_or(last);
        }
        if down {
            self.selected = if self.selected >= last {
                0
            } else {
                self.selected + 1
            };
        }
        if page_up {
            self.selected = self.selected.saturating_sub(VISIBLE_ROWS);
        }
        if page_down {
            self.selected = (self.selected + VISIBLE_ROWS).min(last);
        }
        if self.selected != before {
            self.scroll_to_selected = true;
        }
        if enter && let Some(item) = self.selected_item() {
            return Some(Outcome::Run(item.command.clone(), item.label.clone()));
        }

        let mut clicked = None;
        let modal = egui::Modal::new(egui::Id::unique("command-palette"))
            .area(
                egui::Modal::default_area(egui::Id::unique("command-palette-area"))
                    .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 80.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(560.0);
                let input = text_field(ui, &mut self.query, tr().palette_hint(), f32::INFINITY);
                if !self.focus_requested {
                    input.request_focus();
                    self.focus_requested = true;
                }
                if input.changed() {
                    self.refilter();
                }
                ui.add_space(4.0);
                if self.matches.is_empty() {
                    ui.label(RichText::new(tr().palette_no_results()).color(theme.ui.text_muted));
                    return;
                }
                clicked = self.list(ui, theme);
            });
        if let Some(index) = clicked {
            let item = &self.items[index];
            return Some(Outcome::Run(item.command.clone(), item.label.clone()));
        }
        modal.should_close().then_some(Outcome::Closed)
    }

    /// Elenco virtualizzato; restituisce l'indice dell'elemento cliccato.
    fn list(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<usize> {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let row_height = ui.fonts_mut(|f| f.row_height(&font)) + 2.0 * ui.spacing().button_padding.y + 2.0;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("command-palette-scroll")
            .max_height(row_height * VISIBLE_ROWS as f32)
            .auto_shrink([false, true]);
        if std::mem::take(&mut self.scroll_to_selected) {
            // Tiene la selezione visibile: la porta in cima se è sopra, in fondo se è sotto.
            #[allow(clippy::cast_precision_loss)]
            let top = row_height * self.selected as f32;
            #[allow(clippy::cast_precision_loss)]
            let bottom = top + row_height - row_height * VISIBLE_ROWS as f32;
            scroll = scroll.vertical_scroll_offset(self.scroll_offset.min(top).max(bottom).max(0.0));
        }
        let mut clicked = None;
        let output = scroll.show_rows(ui, row_height, self.matches.len(), |ui, range| {
            for row in range {
                let index = self.matches[row];
                let item = &self.items[index];
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), row_height), Sense::click());
                let selected = row == self.selected;
                if selected {
                    ui.painter()
                        .rect_filled(rect, theme.shape.radius, theme.ui.selection_bg);
                } else if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, theme.shape.radius, theme.ui.surface_hover_bg);
                }
                let inner = rect.shrink2(egui::vec2(8.0, 0.0));
                let mut room = inner.width();
                if !item.hint.is_empty() {
                    let hint = ui.painter().text(
                        inner.right_center(),
                        egui::Align2::RIGHT_CENTER,
                        &item.hint,
                        font.clone(),
                        theme.ui.text_muted,
                    );
                    room -= hint.width() + 12.0;
                }
                let color = if selected {
                    theme.ui.text_strong
                } else {
                    theme.ui.text
                };
                // Un nome lungo si accorcia invece di finire sopra la scorciatoia.
                let label =
                    egui::WidgetText::from(egui::RichText::new(&item.label).font(font.clone()).color(color))
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            room.max(40.0),
                            egui::TextStyle::Body,
                        );
                let at = egui::pos2(inner.left(), inner.center().y - label.size().y / 2.0);
                ui.painter().galley(at, label, color);
                if response.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                    self.selected = row; // il mouse segue la selezione (e l'anteprima dei temi)
                }
                if response.clicked() {
                    clicked = Some(index);
                }
            }
        });
        self.scroll_offset = output.state.clamped_offset().y;
        clicked
    }
}

/// Aggiunge `label` in cima ai recenti.
pub fn remember(recent: &mut Vec<String>, label: &str) {
    recent.retain(|r| r != label);
    recent.insert(0, label.to_owned());
    recent.truncate(MAX_RECENT);
}

/// Indici degli elementi che corrispondono a `query`, dal più pertinente. A parità di punteggio (e a ricerca
/// vuota) resta l'ordine originale.
pub fn filter(items: &[Item], query: &str) -> Vec<usize> {
    let query = query.trim();
    let mut scored: Vec<(i32, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| score(query, &item.label).map(|s| (s, i)))
        .collect();
    scored.sort_by_key(|&(s, i)| (std::cmp::Reverse(s), i));
    scored.into_iter().map(|(_, i)| i).collect()
}

/// Punteggio di `text` per `query`, `None` se non corrisponde. Tutte le parole della query devono comparire, in
/// ordine, come sottosequenze di caratteri (senza distinzione di maiuscole). Pesano di più le corrispondenze
/// a inizio parola, consecutive e la query trovata per intero.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let query: String = query.chars().flat_map(char::to_lowercase).collect();
    let mut total = 0;
    let mut from = 0;
    let letters: Vec<char> = query.split_whitespace().flat_map(str::chars).collect();
    let mut done = 0;
    for word in query.split_whitespace() {
        let len = word.chars().count();
        let (s, end) = score_word(&letters[done..], len, &text, from)?;
        total += s;
        from = end;
        done += len;
    }
    let joined: String = text.iter().collect();
    if !query.trim().is_empty() && joined.contains(query.trim()) {
        total += 50;
    }
    Some(total)
}

/// Le lettere compaiono tutte nel testo, in ordine.
fn is_subsequence(letters: &[char], text: &[char]) -> bool {
    let mut rest = text.iter();
    letters.iter().all(|c| rest.any(|t| t == c))
}

/// Punteggio di una parola (le prime `len` di `letters`, che contiene anche le parole successive) a partire da `from`;
/// restituisce anche la posizione dopo l'ultimo carattere trovato.
fn score_word(letters: &[char], len: usize, text: &[char], from: usize) -> Option<(i32, usize)> {
    let is_boundary = |i: usize| i == 0 || !text[i - 1].is_alphanumeric();
    let mut score = 0;
    let mut pos = from;
    let mut previous: Option<usize> = None;
    for (k, &c) in letters[..len].iter().enumerate() {
        // Preferisce un inizio di parola se c'è più avanti e dopo c'è ancora tutto il resto della ricerca («hub» in
        // «github-helper» non deve saltare alla `h` di «helper»), altrimenti la prima occorrenza.
        let first = (pos..text.len()).find(|&i| text[i] == c)?;
        let at = if previous.is_some_and(|p| p + 1 == first) {
            first
        } else {
            (first..text.len())
                .find(|&i| {
                    text[i] == c && is_boundary(i) && is_subsequence(&letters[k + 1..], &text[i + 1..])
                })
                .unwrap_or(first)
        };
        if at == 0 {
            score += 15;
        } else if is_boundary(at) {
            score += 10;
        }
        if previous.is_some_and(|p| p + 1 == at) {
            score += 5;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let gap = (at - pos).min(10) as i32;
        score += 1 - gap;
        previous = Some(at);
        pos = at + 1;
    }
    Some((score, pos))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn items(labels: &[&str]) -> Vec<Item> {
        labels
            .iter()
            .map(|l| Item::new(Command::ShortcutWindow, *l, ""))
            .collect()
    }

    fn labels(items: &[Item], query: &str) -> Vec<String> {
        filter(items, query)
            .into_iter()
            .map(|i| items[i].label.clone())
            .collect()
    }

    #[test]
    fn matching_is_fuzzy_case_insensitive_and_ordered_by_word() {
        assert!(score("", "Fetch").is_some(), "ricerca vuota: tutto");
        assert!(score("fetch", "Fetch All").is_some());
        assert!(score("FTC", "fetch").is_some(), "sottosequenza");
        assert!(
            score("nord tema", "Tema: Nord").is_none(),
            "le parole vanno in ordine"
        );
        assert!(score("tema nord", "Tema: Nord").is_some());
        assert!(score("xyz", "Fetch").is_none());
        assert!(
            score("città", "Repo: CITTÀ").is_some(),
            "minuscole anche fuori dall'ASCII"
        );
        // Un inizio di parola più avanti non deve far perdere una corrispondenza già trovata.
        assert!(score("hub", "Repo: github-helper").is_some());
        assert!(score("pay", "Repo: epay-portal").is_some());
        assert!(score("ush", "Push upstream").is_some());
        assert!(score("repo hub", "Repo: github-repo-helper").is_some());
    }

    #[test]
    fn better_matches_come_first_and_ties_keep_the_original_order() {
        let list = items(&[
            "Tema: Gruvbox Dark",
            "Push",
            "Bulk: Pull",
            "Pull",
            "Repo: payments-pull-worker",
        ]);
        assert_eq!(labels(&list, "pull")[0], "Pull", "parola intera a inizio testo");
        assert_eq!(labels(&list, "pul").len(), 3);
        // Iniziali delle parole.
        assert_eq!(labels(&list, "tgd"), vec!["Tema: Gruvbox Dark"]);
        // Ricerca vuota: ordine originale.
        assert_eq!(labels(&list, " ").len(), 5);
        assert_eq!(labels(&list, "")[0], "Tema: Gruvbox Dark");
    }

    #[test]
    fn word_starts_beat_scattered_letters() {
        let list = items(&["Repo: dashboard-bench", "Dashboard del workspace"]);
        assert_eq!(labels(&list, "dash")[0], "Dashboard del workspace");
        let list = items(&["Apri cartella font", "Apri cartella temi"]);
        assert_eq!(labels(&list, "ct")[0], "Apri cartella temi", "c-artella t-emi");
    }

    #[test]
    fn recent_commands_go_first_and_are_capped() {
        let mut recent = Vec::new();
        for l in ["a", "b", "c", "a", "d", "e", "f", "g"] {
            remember(&mut recent, l);
        }
        assert_eq!(recent, vec!["g", "f", "e", "d", "a"]);
        let palette = CommandPalette::new(items(&["x", "d", "y", "g"]), &recent);
        let shown: Vec<&str> = palette
            .matches
            .iter()
            .map(|&i| palette.items[i].label.as_str())
            .collect();
        assert_eq!(shown, vec!["g", "d", "x", "y"]);
    }
}
