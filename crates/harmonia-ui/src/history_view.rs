//! Vista history (spike): grafo dei commit virtualizzato + colonne di testo.
//!
//! Si disegnano solo le righe visibili (`ScrollArea::show_rows`); il grafo della finestra visibile viene
//! dal layout incrementale di `harmonia-core` senza ricalcoli. Colori e font arrivano solo dal tema.

use harmonia_i18n::tr;
use std::sync::Arc;

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use harmonia_core::graph::{Anchor, EdgeKind};
use harmonia_core::history::{CommitOrder, History, LoadState};
use harmonia_core::repo::RepoHandle;
use harmonia_core::{RefKind, RefLabel};
use harmonia_git::history::HistoryLoader;
use harmonia_git::{GitBackend, LogQuery};
use harmonia_theme::Theme;

use crate::history_filter::HistoryFilter;
use crate::list_nav;

/// Ricaricamento in corso: la lista mostrata resta quella di prima finché questo non ha letto abbastanza righe da
/// prenderne il posto senza spostare la vista.
#[derive(Debug)]
struct Reload {
    loader: HistoryLoader,
    /// Commit selezionato, da ritrovare nella lista nuova.
    wanted: Option<harmonia_core::Oid>,
    found: Option<usize>,
    /// Righe nuove in cui è già stato cercato.
    scanned: usize,
}

#[derive(Debug)]
pub struct HistoryView {
    backend: Arc<dyn GitBackend>,
    repo: RepoHandle,
    loader: HistoryLoader,
    next: Option<Reload>,
    /// Indice in [`History::rows`] (non nella lista filtrata).
    selected: Option<usize>,
    /// Riga su cui è stato aperto il menu contestuale.
    menu_row: Option<usize>,
    /// Azione scelta dal menu, da ritirare con [`HistoryView::take_action`].
    action: Option<HistoryAction>,
    /// Commit da selezionare e mostrare appena è caricato (da ricerca o timeline).
    reveal: Option<harmonia_core::Oid>,
    /// Commit da riselezionare dopo un ricaricamento, senza scorrere.
    reselect: Option<harmonia_core::Oid>,
    filter: HistoryFilter,
    view: list_nav::View,
    /// Fine (esclusa) delle righe disegnate nell'ultimo frame.
    drawn_end: usize,
    /// Scorrimento da rimettere appena il filtro ha riconfrontato le righe: nel frattempo la lista è più corta.
    restore: Option<f32>,
    /// C'è un bisect in corso: il menu propone di giudicare i commit invece di avviarne uno.
    bisecting: bool,
    /// Una scrittura è in corso sul repo: le azioni del menu che scrivono sono disabilitate.
    busy: bool,
    /// Benchmark di scroll (`HARMONIA_BENCH_SCROLL=1`): offset forzato a ogni frame.
    pub bench_offset: Option<f32>,
}

/// Azioni dal menu contestuale di un commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryAction {
    CherryPick(harmonia_core::Oid),
    Revert(harmonia_core::Oid),
    /// Branch o SHA da integrare nel branch corrente.
    Merge(String),
    /// Branch o SHA su cui riapplicare il branch corrente.
    Rebase(String),
    /// Sposta il branch corrente su questo commit.
    Reset(harmonia_core::Oid),
    /// Rebase interattivo dei commit da questo (incluso) a HEAD.
    InteractiveRebase(harmonia_core::Oid),
    /// Punto di partenza del nuovo branch (SHA).
    NewBranch(String),
    /// Commit su cui creare il tag (SHA).
    NewTag(String),
    /// Nome del tag da eliminare.
    DeleteTag(String),
    CopySha(harmonia_core::Oid),
    /// Salva il commit come file di patch (`summary` per il nome proposto).
    SavePatch(harmonia_core::Oid, String),
    CopyPatch(harmonia_core::Oid),
    /// Avvia un bisect: questo commit è buono, HEAD cattivo.
    BisectStart(harmonia_core::Oid),
    /// Giudica un commit durante un bisect.
    BisectMark(harmonia_core::repo::BisectMark, harmonia_core::Oid),
    /// Confronto tra due revisioni (branch, tag o SHA): da `base` a `target`.
    Compare {
        base: String,
        target: String,
    },
}

impl HistoryView {
    /// Seleziona `id` e scorre fino a lui (anche se la history è ancora in caricamento).
    /// I filtri vengono tolti, altrimenti il commit potrebbe non essere nella lista.
    pub fn reveal(&mut self, id: harmonia_core::Oid) {
        self.reveal = Some(id);
        self.reselect = None;
        if self.filter.is_active() {
            self.filter.clear();
        }
    }

    /// Ricarica la history (ref cambiati, nuovo commit…) tenendo filtri, commit selezionato e posizione: la lista
    /// mostrata si sostituisce in [`Self::poll`], quando quella nuova è pronta.
    pub fn reload(&mut self, ctx: &egui::Context) {
        let loader = spawn_loader(&self.backend, &self.repo, self.filter.branch(), ctx);
        self.filter.refresh_path(&self.backend, &self.repo, ctx);
        let nothing_to_keep = {
            let h = self.read();
            h.is_empty() || matches!(h.state, LoadState::Failed(_))
        };
        if nothing_to_keep {
            self.replace(loader);
            return;
        }
        // Se la lista mostrata si stava ancora caricando si ferma lì: un caricamento alla volta.
        self.loader.cancel();
        self.next = Some(Reload {
            loader,
            wanted: None,
            found: None,
            scanned: 0,
        });
    }

    /// Mostra subito `loader`, anche se è ancora vuoto.
    fn replace(&mut self, loader: HistoryLoader) {
        self.reselect = self.selected_commit().or(self.reselect);
        self.selected = None;
        self.menu_row = None;
        self.next = None;
        self.restore = None;
        self.loader = loader;
        self.filter.rescan();
    }

    /// Sostituisce la lista con quella ricaricata, se è pronta: tutta, o almeno fino alle righe in vista e al commit
    /// selezionato. Da chiamare a ogni frame.
    pub fn poll(&mut self) {
        if self.next.is_none() {
            return;
        }
        let wanted = self.selected_commit().or(self.reselect);
        let Some(next) = &mut self.next else { return };
        let ready = {
            let h = next
                .loader
                .history
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if next.wanted != wanted {
                (next.wanted, next.found, next.scanned) = (wanted, None, 0);
            }
            if let Some(id) = wanted
                && next.found.is_none()
            {
                next.found = h.rows[next.scanned..]
                    .iter()
                    .position(|r| r.id == id)
                    .map(|i| i + next.scanned);
                next.scanned = h.len();
            }
            // Con un filtro sulle righe non si sa quante ne servano: si aspetta la fine.
            let enough = !self.filter.filters_rows()
                && h.len() >= self.drawn_end.max(1)
                && (wanted.is_none() || next.found.is_some());
            enough || !matches!(h.state, LoadState::Loading)
        };
        if !ready {
            return;
        }
        let Some(next) = self.next.take() else { return };
        let menu = self.menu_row.and_then(|i| self.read().rows.get(i).map(|r| r.id));
        self.loader = next.loader;
        self.selected = next.found;
        self.reselect = None;
        self.menu_row = menu.and_then(|id| self.read().rows.iter().position(|r| r.id == id));
        if self.filter.filters_rows() {
            self.filter.rescan();
            self.restore.get_or_insert(self.view.offset);
        }
    }

    pub fn set_bisecting(&mut self, on: bool) {
        self.bisecting = on;
    }

    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    pub fn take_action(&mut self) -> Option<HistoryAction> {
        self.action.take()
    }

    /// Deseleziona il commit (es. quando si mostra uno stash nel pannello di dettaglio).
    pub fn clear_selection(&mut self) {
        self.selected = None;
        // Anche quella in attesa di un ricaricamento, altrimenti tornerebbe da sola.
        self.reselect = None;
    }

    /// Commit selezionato nella lista, se c'è.
    pub fn selected_commit(&self) -> Option<harmonia_core::Oid> {
        let h = self.read();
        self.selected.and_then(|i| h.rows.get(i)).map(|r| r.id)
    }

    pub fn is_loading(&self) -> bool {
        self.next.is_some() || matches!(self.read().state, LoadState::Loading)
    }
}

const LANE_W: f32 = 14.0;
const GRAPH_PAD: f32 = 6.0;
/// Oltre questo numero di colonne il grafo viene tagliato (le lane restano corrette, solo non visibili).
const MAX_GRAPH_COLS: f32 = 40.0;

impl HistoryView {
    pub fn open(backend: Arc<dyn GitBackend>, repo: RepoHandle, ctx: &egui::Context) -> Self {
        let loader = spawn_loader(&backend, &repo, None, ctx);
        Self {
            backend,
            repo,
            loader,
            next: None,
            selected: None,
            bench_offset: None,
            menu_row: None,
            action: None,
            reveal: None,
            reselect: None,
            filter: HistoryFilter::default(),
            view: list_nav::View::default(),
            drawn_end: 0,
            restore: None,
            bisecting: false,
            busy: false,
        }
    }

    /// Riepilogo per la status bar.
    pub fn status(&self) -> String {
        let h = self.read();
        let n = tr().format_thousands(h.len());
        if let Some(rows) = self.filter.rows() {
            let shown = tr().format_thousands(rows.len());
            return tr().hist_filtered(&shown, &n, self.filter.is_scanning(&h));
        }
        let metrics = crate::prefs::get().show_metrics;
        let first = h
            .first_page
            .filter(|_| metrics)
            .map(|d| tr().hist_first_page(d.as_millis()))
            .unwrap_or_default();
        match &h.state {
            LoadState::Loading => tr().hist_loading(&n, &first),
            // Interrotto per ricaricare: sta arrivando la lista nuova.
            LoadState::Cancelled if self.next.is_some() => tr().hist_loading(&n, &first),
            LoadState::Done { .. } if !metrics => tr().hist_count(&n),
            LoadState::Done { elapsed } => tr().hist_loaded(
                &n,
                h.order.map_or("", order_label),
                elapsed.as_millis(),
                &first,
                h.graph.max_cols(),
            ),
            LoadState::Cancelled => tr().hist_cancelled(&n),
            LoadState::Failed(e) => tr().hist_error(e),
        }
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, History> {
        self.loader
            .history
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        if self.filter.take_branch_changed() {
            // È un'altra lista, non la stessa aggiornata: quella di prima non va tenuta in vista.
            let loader = spawn_loader(&self.backend, &self.repo, self.filter.branch(), ui.ctx());
            self.replace(loader);
        }
        let history = self.loader.history.clone();
        let h = history.read().unwrap_or_else(std::sync::PoisonError::into_inner);

        let bar = self.filter.bar(ui, theme, &h);
        if bar.path_submitted {
            self.filter.start_path_search(&self.backend, &self.repo, ui.ctx());
        }
        ui.add_space(4.0);
        if self.filter.update(&h) {
            ui.ctx().request_repaint();
        }
        if self.filter.take_path_refreshed() {
            self.restore.get_or_insert(self.view.offset);
        }
        if let LoadState::Failed(e) = &h.state {
            ui.colored_label(theme.ui.error, e);
            return;
        }
        let row_h = (theme.typography.size * theme.typography.line_height + 8.0).round();
        let font = FontId::proportional(theme.typography.size);
        let mono = FontId::monospace(theme.typography.size);

        // Righe mostrate: tutte, o solo quelle che passano i filtri (indici in `h.rows`).
        let index = self.filter.rows();
        let len = index.map_or(h.len(), <[u32]>::len);
        let abs = |d: usize| index.map_or(d, |rows| rows[d] as usize);
        let display_of = |i: usize| match index {
            #[allow(clippy::cast_possible_truncation)]
            Some(rows) => rows.binary_search(&(i as u32)).ok(),
            None => Some(i),
        };

        // Commit da riselezionare dopo un ricaricamento.
        if let Some(id) = self.reselect {
            if let Some(i) = h.rows.iter().position(|r| r.id == id) {
                self.selected = Some(i);
                self.reselect = None;
            } else if !matches!(h.state, LoadState::Loading) && self.next.is_none() {
                self.reselect = None;
            }
        }
        // Commit richiesto da fuori: quando compare tra le righe caricate lo si seleziona e lo si porta in vista.
        let mut scroll_to = None;
        if let Some(id) = self.reveal
            && let Some(i) = h.rows.iter().position(|r| r.id == id)
        {
            self.selected = Some(i);
            self.reveal = None;
            self.reselect = None;
            #[allow(clippy::cast_precision_loss)]
            if let Some(d) = display_of(i) {
                scroll_to = Some((d as f32 * row_h - row_h * 3.0).max(0.0));
            }
        } else if self.reveal.is_some() && self.next.is_none() && !matches!(h.state, LoadState::Loading) {
            self.reveal = None; // non raggiungibile dai ref: niente da mostrare
        }
        if let Some(offset) = self.restore {
            scroll_to = scroll_to.or(Some(offset));
            if !self.filter.is_scanning(&h) {
                self.restore = None;
            }
        } else if scroll_to.is_none()
            && len > 0
            && let Some(step) = list_nav::arrow(ui)
            && let Some(d) = step.target(self.selected.and_then(display_of), self.view, row_h, len)
        {
            self.selected = Some(abs(d));
            self.reselect = None;
            scroll_to = self.view.offset_to_show(d, row_h);
        }

        if index.is_some_and(<[u32]>::is_empty) && !self.filter.is_scanning(&h) {
            ui.label(RichText::new(tr().hist_filter_none()).color(theme.ui.text_muted));
            return;
        }
        if h.is_empty() && self.next.is_none() && matches!(h.state, LoadState::Done { .. }) {
            ui.label(RichText::new(tr().hist_no_commits()).color(theme.ui.text_muted));
            return;
        }

        let columns = Column::visible(ui.ctx(), &Column::HISTORY, ui.available_width());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            header(ui, theme, &Column::HISTORY, &columns);
            let output = {
                let mut area = egui::ScrollArea::vertical();
                if let Some(offset) = scroll_to {
                    area = area.vertical_scroll_offset(offset);
                }
                if let Some(offset) = self.bench_offset {
                    #[allow(clippy::cast_precision_loss)]
                    let content = (len.max(1) as f32 * row_h - 800.0).max(1.0);
                    area = area.vertical_scroll_offset(offset % content);
                }
                area
            }
            .auto_shrink(false)
            .show_rows(ui, row_h, len, |ui, range| {
                self.drawn_end = range.end;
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

                // Selezione e hover.
                let pointer_row = response
                    .hover_pos()
                    .map(|p| {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let offset = ((p.y - rect.top()) / row_h) as usize;
                        range.start + offset
                    })
                    .filter(|&d| d < len)
                    .map(abs);
                if response.clicked() {
                    list_nav::focus_main(ui.ctx());
                    self.selected = pointer_row;
                    self.reselect = None;
                }
                if response.secondary_clicked() {
                    self.menu_row = pointer_row;
                }
                let menu_target = self.menu_row.and_then(|i| h.rows.get(i)).map(|row| {
                    // Merge e rebase usano il nome del branch locale, se la riga ne ha uno (messaggi più chiari).
                    let branch = h.refs.get(&row.id).and_then(|labels| {
                        labels
                            .iter()
                            .find(|l| l.kind == RefKind::LocalBranch)
                            .map(|l| l.name.clone())
                    });
                    let tags: Vec<String> = h
                        .refs
                        .get(&row.id)
                        .map(|labels| {
                            labels
                                .iter()
                                .filter(|l| l.kind == RefKind::Tag)
                                .map(|l| l.name.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    // HEAD è su questo commit: merge e rebase su sé stesso non hanno senso.
                    let head_here = h.refs.get(&row.id).is_some_and(|l| l.iter().any(|l| l.is_head));
                    (
                        row.id,
                        branch,
                        row.summary.to_string(),
                        tags,
                        head_here,
                        row.merge,
                    )
                });
                let selected_id = self.selected.and_then(|i| h.rows.get(i)).map(|r| r.id);
                let (bisecting, busy) = (self.bisecting, self.busy);
                let mut chosen = None;
                // Clic destro fuori dalle righe: nessun menu (sarebbe vuoto).
                if menu_target.is_some() {
                    response.context_menu(|ui| {
                        let Some((id, branch, summary, tags, head_here, merge)) = &menu_target else {
                            return;
                        };
                        let short: String = summary.chars().take(48).collect();
                        ui.label(RichText::new(format!("{} {short}", id.short(8))).small());
                        ui.separator();
                        let target = branch.clone().unwrap_or_else(|| id.to_string());
                        // `help`: spiegazione del concetto git, mostrata come tooltip.
                        // `writes`: l'azione scrive sul repo, quindi non mentre un'altra scrittura è in corso.
                        let mut item = |ui: &mut egui::Ui,
                                        text: &str,
                                        help: Option<&str>,
                                        action: HistoryAction| {
                            let writes =
                                !matches!(action, HistoryAction::CopySha(_) | HistoryAction::Compare { .. });
                            let self_target = *head_here
                                && matches!(action, HistoryAction::Merge(_) | HistoryAction::Rebase(_));
                            // Git rifiuta: bisognerebbe dire rispetto a quale genitore.
                            let merge_target = *merge
                                && matches!(action, HistoryAction::CherryPick(_) | HistoryAction::Revert(_));
                            let button = ui.add_enabled(
                                !(writes && busy) && !self_target && !merge_target,
                                egui::Button::new(text),
                            );
                            let button = match help {
                                Some(h) => button.on_hover_text(h),
                                None => button,
                            }
                            .on_disabled_hover_text(if self_target {
                                tr().hist_already_here()
                            } else if merge_target {
                                tr().hist_is_merge()
                            } else {
                                tr().wc_busy()
                            });
                            if button.clicked() {
                                chosen = Some(action);
                                ui.close();
                            }
                        };
                        item(
                            ui,
                            tr().hist_cherry_pick(),
                            Some(tr().help_cherry_pick()),
                            HistoryAction::CherryPick(*id),
                        );
                        item(
                            ui,
                            tr().hist_revert(),
                            Some(tr().help_revert()),
                            HistoryAction::Revert(*id),
                        );
                        item(
                            ui,
                            &tr().hist_merge_into_current(
                                branch.as_deref().unwrap_or(tr().hist_this_commit()),
                            ),
                            Some(tr().help_merge()),
                            HistoryAction::Merge(target.clone()),
                        );
                        item(
                            ui,
                            tr().hist_rebase_onto(),
                            Some(tr().help_rebase()),
                            HistoryAction::Rebase(target.clone()),
                        );
                        item(
                            ui,
                            tr().hist_interactive_rebase(),
                            Some(tr().help_interactive_rebase()),
                            HistoryAction::InteractiveRebase(*id),
                        );
                        item(
                            ui,
                            tr().hist_reset_here(),
                            Some(tr().help_reset()),
                            HistoryAction::Reset(*id),
                        );
                        ui.separator();
                        if bisecting {
                            use harmonia_core::repo::BisectMark;
                            item(
                                ui,
                                tr().bisect_mark_good_menu(),
                                Some(tr().bisect_good_help()),
                                HistoryAction::BisectMark(BisectMark::Good, *id),
                            );
                            item(
                                ui,
                                tr().bisect_mark_bad_menu(),
                                Some(tr().bisect_bad_help()),
                                HistoryAction::BisectMark(BisectMark::Bad, *id),
                            );
                        } else {
                            item(
                                ui,
                                tr().bisect_start_menu(),
                                Some(tr().help_bisect()),
                                HistoryAction::BisectStart(*id),
                            );
                        }
                        ui.separator();
                        item(
                            ui,
                            tr().compare_with_head(),
                            Some(tr().help_compare_merge_base()),
                            HistoryAction::Compare {
                                base: "HEAD".to_owned(),
                                target: target.clone(),
                            },
                        );
                        // Due commit qualsiasi: si seleziona il primo e si apre il menu sul secondo.
                        if let Some(selected) = selected_id.filter(|s| s != id) {
                            item(
                                ui,
                                &tr().compare_with_selected(&selected.short(8)),
                                Some(tr().help_compare_merge_base()),
                                HistoryAction::Compare {
                                    base: selected.to_string(),
                                    target: target.clone(),
                                },
                            );
                        }
                        ui.separator();
                        item(
                            ui,
                            tr().hist_new_branch(),
                            None,
                            HistoryAction::NewBranch(id.to_string()),
                        );
                        item(
                            ui,
                            tr().hist_new_tag(),
                            None,
                            HistoryAction::NewTag(id.to_string()),
                        );
                        item(ui, tr().hist_copy_sha(), None, HistoryAction::CopySha(*id));
                        item(
                            ui,
                            tr().hist_save_patch(),
                            Some(tr().help_patch()),
                            HistoryAction::SavePatch(*id, summary.clone()),
                        );
                        item(
                            ui,
                            tr().hist_copy_patch(),
                            Some(tr().help_patch()),
                            HistoryAction::CopyPatch(*id),
                        );
                        if !tags.is_empty() {
                            ui.separator();
                            for tag in tags {
                                item(
                                    ui,
                                    &tr().hist_delete_tag(tag),
                                    None,
                                    HistoryAction::DeleteTag(tag.clone()),
                                );
                            }
                        }
                    });
                }
                if chosen.is_some() {
                    self.action = chosen;
                }
                for d in range.clone() {
                    let i = abs(d);
                    let fill = if Some(i) == self.selected {
                        theme.ui.selection_bg
                    } else if Some(i) == pointer_row {
                        theme.ui.surface_hover_bg
                    } else {
                        continue;
                    };
                    painter.rect_filled(row_rect(d), 0.0, fill);
                }

                // Grafo (solo senza filtri sulle righe: le righe filtrate non sono consecutive).
                let vis = if index.is_some() {
                    harmonia_core::graph::Visible {
                        nodes: &[],
                        edges: &[],
                        spans: Vec::new(),
                    }
                } else {
                    h.graph.visible(range.clone())
                };
                let cols = vis
                    .nodes
                    .iter()
                    .map(|n| n.col)
                    .chain(vis.spans.iter().map(|s| s.col))
                    .chain(vis.edges.iter().map(|e| e.from.max(e.to)))
                    .max()
                    .map_or(1.0, |c| f32::from(c) + 1.0)
                    .min(MAX_GRAPH_COLS);
                let graph_w = if index.is_some() {
                    GRAPH_PAD
                } else {
                    GRAPH_PAD * 2.0 + cols * LANE_W
                };
                let graph_rect = Rect::from_min_size(rect.min, vec2(graph_w, rect.height()));
                let gp = painter.with_clip_rect(graph_rect);
                let x = |col: u16| rect.left() + GRAPH_PAD + (f32::from(col) + 0.5) * LANE_W;
                let y = |row: u32, anchor: Anchor| {
                    let r = row_rect(row as usize);
                    match anchor {
                        Anchor::Top => r.top(),
                        Anchor::Center => r.center().y,
                        Anchor::Bottom => r.bottom(),
                    }
                };
                let lane_stroke = |color: u32| Stroke::new(1.6, theme.graph.lane(color as usize));
                #[allow(clippy::cast_possible_truncation)]
                let (first, last) = (range.start as u32, range.end.saturating_sub(1) as u32);

                for s in &vis.spans {
                    let (y0, y1) = (
                        if s.start_row < first {
                            rect.top()
                        } else {
                            y(s.start_row, s.start)
                        },
                        if s.end_row > last {
                            rect.bottom()
                        } else {
                            y(s.end_row, s.end)
                        },
                    );
                    if y1 > y0 {
                        gp.line_segment([pos2(x(s.col), y0), pos2(x(s.col), y1)], lane_stroke(s.color));
                    }
                }
                for e in vis.edges {
                    let (a, b) = match e.kind {
                        EdgeKind::MergeIn => (
                            pos2(x(e.from), y(e.row, Anchor::Top)),
                            pos2(x(e.to), y(e.row, Anchor::Center)),
                        ),
                        EdgeKind::ForkOut => (
                            pos2(x(e.from), y(e.row, Anchor::Center)),
                            pos2(x(e.to), y(e.row, Anchor::Bottom)),
                        ),
                        EdgeKind::Stub => {
                            let c = y(e.row, Anchor::Center);
                            let a = pos2(x(e.from), c);
                            (a, pos2(a.x + LANE_W * 0.4, c + row_h * 0.4))
                        }
                    };
                    gp.line_segment([a, b], lane_stroke(e.color));
                }
                for (offset, node) in vis.nodes.iter().enumerate() {
                    let i = range.start + offset;
                    let center = pos2(x(node.col), row_rect(i).center().y);
                    let color = theme.graph.lane(node.color as usize);
                    let is_head = h
                        .refs
                        .get(&h.rows[i].id)
                        .is_some_and(|l| l.iter().any(|l| l.is_head));
                    if is_head {
                        gp.circle(
                            center,
                            5.5,
                            theme.ui.window_bg,
                            Stroke::new(2.5, theme.graph.head),
                        );
                    } else if node.merge {
                        gp.circle(center, 3.5, theme.ui.window_bg, Stroke::new(1.8, color));
                    } else {
                        gp.circle_filled(center, 4.0, color);
                    }
                }

                // Colonne di testo: ref + messaggio, poi le colonne a destra (larghezze dall'intestazione).
                let placed = place(&columns, rect.right() - 8.0);
                let message_end = placed.first().map_or(rect.right() - 8.0, |(_, x, _)| x - 12.0);
                let muted = theme.ui.text_muted;
                for d in range.clone() {
                    let row = &h.rows[abs(d)];
                    let r = row_rect(d);
                    let cy = r.center().y;
                    let mut cursor = rect.left() + graph_w + 4.0;
                    let summary_clip = Rect::from_x_y_ranges(cursor..=message_end, r.y_range());
                    let sp = painter.with_clip_rect(summary_clip);
                    if let Some(labels) = h.refs.get(&row.id) {
                        // Le etichette lasciano al messaggio almeno una parte della riga (o tutto quello che gli serve).
                        let summary = sp.layout_no_wrap(row.summary.to_string(), font.clone(), theme.ui.text);
                        let keep = summary.size().x.min((message_end - cursor) * MESSAGE_SHARE);
                        let badges_end = message_end - keep - 4.0;
                        for (i, label) in labels.iter().enumerate() {
                            let room = badges_end - cursor;
                            if i > 0 && room < MIN_BADGE_WIDTH {
                                let more = format!("+{}", labels.len() - i);
                                let more =
                                    sp.text(pos2(cursor, cy), Align2::LEFT_CENTER, more, font.clone(), muted);
                                cursor += more.width() + 4.0;
                                break;
                            }
                            let room = room.max(MIN_BADGE_WIDTH);
                            cursor += ref_badge(&sp, pos2(cursor, cy), room, label, theme, &font) + 4.0;
                        }
                    }
                    crate::layout::elided_text(
                        &sp,
                        pos2(cursor, cy),
                        message_end - cursor,
                        &*row.summary,
                        font.clone(),
                        theme.ui.text,
                    );
                    for &(column, x, w) in &placed {
                        let (text, font) = match column {
                            Column::Repo => continue,
                            Column::Author => (h.author(row).to_owned(), &font),
                            Column::Date => (tr().format_date_time(row.time), &font),
                            Column::Sha => (row.id.short(8), &mono),
                        };
                        crate::layout::elided_text(&painter, pos2(x, cy), w - 8.0, text, font.clone(), muted);
                    }
                }
            });
            self.view = list_nav::View::of(&output);
        });
    }
}

/// Spazio minimo del messaggio (grafo compreso) prima che le altre colonne si stringano.
const MESSAGE_MIN_WIDTH: f32 = 200.0;
/// Parte dello spazio tra il grafo e la prima colonna che le etichette dei ref lasciano al messaggio.
const MESSAGE_SHARE: f32 = 0.4;
/// Sotto questa larghezza un'etichetta non si leggerebbe: le restanti si contano (`+2`).
const MIN_BADGE_WIDTH: f32 = 40.0;

/// Colonne a destra del messaggio, nell'ordine in cui compaiono. Larghezza e visibilità stanno nel layout del
/// workspace ([`crate::layout`]). Le liste di commit del workspace (ricerca, timeline) usano le stesse colonne,
/// più quella del repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Column {
    Repo,
    Author,
    Date,
    Sha,
}

impl Column {
    /// Colonne della history di un repo.
    pub(crate) const HISTORY: [Self; 3] = [Self::Author, Self::Date, Self::Sha];
    /// Colonne delle liste di commit di più repo.
    pub(crate) const WORKSPACE: [Self; 4] = [Self::Repo, Self::Author, Self::Date, Self::Sha];
    const MIN_WIDTH: f32 = 48.0;
    const MAX_WIDTH: f32 = 600.0;

    fn key(self) -> &'static str {
        match self {
            Self::Repo => "hist_repo",
            Self::Author => "hist_author",
            Self::Date => "hist_date",
            Self::Sha => "hist_sha",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Repo => "Repo",
            Self::Author => tr().detail_author(),
            Self::Date => tr().detail_date(),
            Self::Sha => "SHA",
        }
    }

    fn default_width(self) -> f32 {
        match self {
            Self::Repo => 150.0,
            Self::Author => 160.0,
            Self::Date => 150.0,
            Self::Sha => 80.0,
        }
    }

    /// Sotto questa larghezza la colonna si nasconde invece di stringersi ancora.
    fn floor(self) -> f32 {
        match self {
            Self::Repo => 90.0,
            Self::Author => 90.0,
            Self::Date => 120.0,
            Self::Sha => 72.0,
        }
    }

    /// Ordine in cui si nascondono quando la lista è stretta: prima lo SHA, poi l'autore.
    fn priority(self) -> u8 {
        match self {
            Self::Sha => 0,
            Self::Author => 1,
            Self::Date => 2,
            Self::Repo => 3,
        }
    }

    /// Colonne visibili con la loro larghezza, adattate a una lista larga `width`: il messaggio tiene almeno
    /// [`MESSAGE_MIN_WIDTH`], le altre si stringono o si nascondono ([`crate::layout::fit_columns`]).
    pub(crate) fn visible(ctx: &egui::Context, set: &[Self], width: f32) -> Vec<(Self, f32)> {
        let columns: Vec<(Self, f32)> = set
            .iter()
            .copied()
            .filter(|c| !crate::layout::hidden(ctx, c.key()))
            .map(|c| {
                let w = crate::layout::size(ctx, c.key()).unwrap_or_else(|| c.default_width());
                (c, w.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH))
            })
            .collect();
        let fit: Vec<_> = columns
            .iter()
            .map(|&(c, want)| crate::layout::FitColumn {
                want,
                floor: c.floor(),
                priority: c.priority(),
            })
            .collect();
        // Margini della riga (8 + 8) e distacco tra il messaggio e la prima colonna (12).
        let budget = width - MESSAGE_MIN_WIDTH - 28.0;
        columns
            .iter()
            .zip(crate::layout::fit_columns(&fit, budget))
            .filter_map(|(&(c, _), w)| w.map(|w| (c, w)))
            .collect()
    }
}

/// Posiziona le colonne allineate a destra fino a `right`: (colonna, x di inizio, larghezza), da sinistra.
pub(crate) fn place(columns: &[(Column, f32)], right: f32) -> Vec<(Column, f32, f32)> {
    let mut x = right;
    let mut out: Vec<_> = columns
        .iter()
        .rev()
        .map(|&(c, w)| {
            x -= w;
            (c, x, w)
        })
        .collect();
    out.reverse();
    out
}

/// Intestazione delle colonne, fissa sopra la lista. I separatori si trascinano per cambiare la larghezza della
/// colonna alla loro destra (doppio clic: larghezza iniziale); col tasto destro si scelgono le colonne visibili.
pub(crate) fn header(ui: &mut egui::Ui, theme: &Theme, set: &[Column], columns: &[(Column, f32)]) {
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
    painter.text(
        pos2(rect.left() + 8.0, cy),
        Align2::LEFT_CENTER,
        tr().hist_col_message(),
        font.clone(),
        muted,
    );
    for (column, x, w) in place(columns, rect.right() - 8.0) {
        painter
            .with_clip_rect(Rect::from_x_y_ranges(x..=x + w - 8.0, rect.y_range()))
            .text(
                pos2(x, cy),
                Align2::LEFT_CENTER,
                column.title(),
                font.clone(),
                muted,
            );

        let edge = x - 6.0;
        let handle = Rect::from_center_size(pos2(edge, cy), vec2(9.0, rect.height()));
        let drag = ui
            .interact(
                handle,
                ui.scope_id().with(("hist_col", column.key())),
                Sense::click_and_drag(),
            )
            .on_hover_text(tr().hist_col_resize());
        let active = drag.hovered() || drag.dragged();
        let line = if active { theme.ui.accent } else { theme.ui.border };
        painter.vline(edge, rect.y_range().shrink(6.0), Stroke::new(1.0, line));
        if active {
            ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if drag.double_clicked() {
            crate::layout::remember(&ctx, column.key(), column.default_width());
        } else if drag.dragged()
            && let Some(pointer) = drag.interact_pointer_pos()
        {
            // Dal puntatore e non dal delta: il layout arrotonda e ignorerebbe i movimenti piccoli.
            let width = (x + w - pointer.x - 6.0).clamp(Column::MIN_WIDTH, Column::MAX_WIDTH);
            crate::layout::remember(&ctx, column.key(), width);
        }
    }
    response.context_menu(|ui| {
        ui.label(RichText::new(tr().hist_col_columns()).small().color(muted));
        for &column in set {
            let mut shown = !crate::layout::hidden(&ctx, column.key());
            if ui.checkbox(&mut shown, column.title()).changed() {
                crate::layout::set_hidden(&ctx, column.key(), !shown);
            }
        }
    });
}

/// Disegna l'etichetta di un ref, larga al più `max_width`, e restituisce la sua larghezza.
fn ref_badge(
    painter: &egui::Painter,
    left_center: Pos2,
    max_width: f32,
    label: &RefLabel,
    theme: &Theme,
    font: &FontId,
) -> f32 {
    let color: Color32 = match label.kind {
        RefKind::Head => theme.refs.head,
        RefKind::LocalBranch if label.is_head => theme.refs.head,
        RefKind::LocalBranch => theme.refs.local_branch,
        RefKind::RemoteBranch => theme.refs.remote_branch,
        RefKind::Tag => theme.refs.tag,
        RefKind::Stash => theme.refs.stash,
    };
    let small = FontId::new(font.size * 0.85, font.family.clone());
    let pad = Vec2::new(5.0, 2.0);
    let galley =
        crate::layout::elided_galley(painter, max_width - pad.x * 2.0, label.name.clone(), small, color);
    let rect = Rect::from_min_size(
        pos2(left_center.x, left_center.y - galley.size().y / 2.0 - pad.y),
        galley.size() + pad * 2.0,
    );
    let fill = if label.is_head {
        theme.ui.selection_bg
    } else {
        theme.ui.panel_bg
    };
    let border = Stroke::new(1.0, color);
    painter.rect(rect, theme.shape.radius, fill, border, egui::StrokeKind::Inside);
    painter.galley(rect.min + pad, galley, color);
    rect.width()
}

/// Avvia il caricamento della history, da tutti i ref o solo da `branch`.
fn spawn_loader(
    backend: &Arc<dyn GitBackend>,
    repo: &RepoHandle,
    branch: Option<&str>,
    ctx: &egui::Context,
) -> HistoryLoader {
    let ctx = ctx.clone();
    let query = LogQuery {
        order: commit_order(),
        revs: branch.map(|b| vec![b.to_owned()]),
        ..LogQuery::default()
    };
    HistoryLoader::spawn(Arc::clone(backend), repo.clone(), query, move || {
        ctx.request_repaint()
    })
}

/// Ordine dei commit: `HARMONIA_COMMIT_ORDER=auto|date|git-date|topo` (default `auto`).
fn commit_order() -> CommitOrder {
    std::env::var("HARMONIA_COMMIT_ORDER")
        .ok()
        .and_then(|s| CommitOrder::parse(&s))
        .unwrap_or_default()
}

/// Nome dell'ordine dei commit nella lingua corrente.
fn order_label(order: CommitOrder) -> &'static str {
    match order {
        CommitOrder::Auto => tr().order_auto(),
        CommitOrder::Date => tr().order_date(),
        CommitOrder::GitDate | CommitOrder::Topo => order.label(),
    }
}
