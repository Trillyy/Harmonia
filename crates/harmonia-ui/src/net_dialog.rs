use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use egui::RichText;
use harmonia_core::repo::{
    BranchPair, Divergence, PullMode, PullOptions, PushOptions, RemoteTarget, RepoHandle, Upstream,
};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;
use harmonia_workspace::bulk::RepoOp;

use crate::task::Task;
use crate::text_menu::TextMenuExt;

const PICKER_HEIGHT: f32 = 300.0;
const TABLE_HEIGHT: f32 = 260.0;

/// Stato del repo aperto che serve alla finestra (letto una volta all'apertura).
#[derive(Debug, Clone, Default)]
pub struct NetInfo {
    pub handle: Option<RepoHandle>,
    pub branch: Option<String>,
    pub upstream: Option<Upstream>,
    /// Nomi dei remote configurati, in ordine.
    pub remotes: Vec<String>,
    pub remote_branches: BTreeMap<String, Vec<String>>,
    /// `origin` se esiste, altrimenti il primo.
    pub preferred: Option<String>,
    /// Branch locali con il loro upstream, nell'ordine dei riferimenti.
    pub locals: Vec<(String, Option<Upstream>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pull(PullMode),
    Push { force: bool },
}

pub enum Response {
    None,
    Close,
    Start(Arc<RepoOp<String>>),
}

/// Una riga della tabella: un branch locale e il branch remoto con cui sincronizzarlo.
#[derive(Debug)]
struct Row {
    local: String,
    upstream: Option<Upstream>,
    is_current: bool,
    selected: bool,
    remote_branch: String,
    /// L'utente ha scritto il branch remoto: non va riproposto quando cambia il remote.
    edited: bool,
    track: bool,
    track_touched: bool,
}

impl Row {
    fn target(&self, remote: &str) -> Option<RemoteTarget> {
        let branch = self.remote_branch.trim();
        (!remote.is_empty() && !branch.is_empty()).then(|| RemoteTarget::new(remote, branch))
    }

    fn upstream_target(&self) -> Option<RemoteTarget> {
        self.upstream.as_ref().and_then(Upstream::target)
    }

    fn is_upstream(&self, remote: &str) -> bool {
        let t = self.target(remote);
        t.is_some() && t == self.upstream_target()
    }

    /// Proposta per il remote: l'upstream se sta su quel remote, altrimenti lo stesso nome del branch locale.
    fn reset_for(&mut self, remote: &str) {
        if !self.edited {
            self.remote_branch = match self.upstream_target() {
                Some(t) if t.remote == remote => t.branch,
                _ => self.local.clone(),
            };
        }
        if !self.track_touched {
            self.track = self.upstream.is_none();
        }
    }

    fn pair(&self) -> BranchPair {
        BranchPair {
            local: self.local.clone(),
            remote_branch: self.remote_branch.trim().to_owned(),
            set_upstream: false,
        }
    }
}

type DivKey = (String, RemoteTarget);
type DivTask = (Vec<DivKey>, Task<Vec<Option<Divergence>>>);

#[derive(Debug)]
pub struct NetDialog {
    kind: Kind,
    info: NetInfo,
    remote: String,
    rows: Vec<Row>,
    divergence: HashMap<DivKey, Option<Divergence>>,
    /// Un solo thread conta i commit di tutte le righe che ne hanno bisogno.
    divergence_task: Option<DivTask>,
}

impl NetDialog {
    pub fn new(kind: Kind, info: NetInfo) -> Self {
        let remote = match info.upstream.as_ref().and_then(Upstream::target) {
            Some(t) => t.remote,
            None => info.preferred.clone().unwrap_or_default(),
        };
        let current = info.branch.as_deref();
        let mut rows: Vec<Row> = info
            .locals
            .iter()
            .map(|(name, upstream)| Row {
                local: name.clone(),
                upstream: upstream.clone(),
                is_current: Some(name.as_str()) == current,
                selected: Some(name.as_str()) == current,
                remote_branch: String::new(),
                edited: false,
                track: false,
                track_touched: false,
            })
            .collect();
        // Branch appena creato senza commit: non compare tra i riferimenti ma resta il corrente.
        if let Some(name) = current
            && !rows.iter().any(|r| r.is_current)
        {
            rows.push(Row {
                local: name.to_owned(),
                upstream: info.upstream.clone(),
                is_current: true,
                selected: true,
                remote_branch: String::new(),
                edited: false,
                track: false,
                track_touched: false,
            });
        }
        rows.sort_by_key(|r| !r.is_current);
        for row in &mut rows {
            row.reset_for(&remote);
        }
        Self {
            kind,
            info,
            remote,
            rows,
            divergence: HashMap::new(),
            divergence_task: None,
        }
    }

    fn known_on_remote(&self, target: &RemoteTarget) -> bool {
        self.info
            .remote_branches
            .get(&target.remote)
            .is_some_and(|b| b.contains(&target.branch))
    }

    /// Commit avanti/indietro di una riga: dall'upstream se coincide, altrimenti dalla cache. Le righe che
    /// mancano vengono contate tutte insieme da un thread.
    fn update_divergence(&mut self, backend: &Arc<dyn GitBackend>, ctx: &egui::Context) {
        if let Some((keys, task)) = &self.divergence_task
            && let Some(values) = task.take()
        {
            self.divergence.extend(keys.iter().cloned().zip(values));
            self.divergence_task = None;
        }
        if self.divergence_task.is_some() {
            return;
        }
        let Some(handle) = self.info.handle.clone() else {
            return;
        };
        let missing: Vec<DivKey> = self
            .rows
            .iter()
            .filter(|r| r.selected && !r.is_upstream(&self.remote))
            .filter_map(|r| r.target(&self.remote).map(|t| (r.local.clone(), t)))
            .filter(|key| self.known_on_remote(&key.1) && !self.divergence.contains_key(key))
            .collect();
        if missing.is_empty() {
            return;
        }
        let backend = Arc::clone(backend);
        let keys = missing.clone();
        let task = Task::spawn("net-divergence", ctx, move || {
            keys.iter()
                .map(|(local, t)| {
                    let local = format!("refs/heads/{local}");
                    let other = format!("refs/remotes/{}", t.full_name());
                    backend.divergence_between(&handle, &local, &other)
                })
                .collect()
        });
        self.divergence_task = Some((missing, task));
    }

    fn row_divergence(&self, row: &Row) -> (Option<Divergence>, bool) {
        if row.is_upstream(&self.remote) {
            return (row.upstream.as_ref().and_then(|u| u.divergence), false);
        }
        let Some(target) = row.target(&self.remote) else {
            return (None, false);
        };
        let key = (row.local.clone(), target);
        if let Some(d) = self.divergence.get(&key) {
            return (*d, false);
        }
        let counting = self
            .divergence_task
            .as_ref()
            .is_some_and(|(keys, _)| keys.contains(&key));
        (None, counting)
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
        backend: &Arc<dyn GitBackend>,
        repo_name: &str,
    ) -> Response {
        self.update_divergence(backend, ctx);
        let mut response = Response::None;
        let modal = egui::Modal::new(egui::Id::unique("net-dialog")).show(ctx, |ui| {
            ui.set_width(640.0);
            let is_pull = self.is_pull();
            ui.heading(if is_pull {
                tr().pull_of(repo_name)
            } else {
                tr().push_of(repo_name)
            });
            if self.info.remotes.is_empty() {
                ui.label(tr().push_no_remote());
                response = self.buttons(ui, false, backend);
                return;
            }
            if self.rows.is_empty() {
                ui.label(tr().net_no_locals());
                response = self.buttons(ui, false, backend);
                return;
            }
            if self.info.branch.is_none() {
                ui.label(RichText::new(tr().net_detached_others()).color(theme.ui.warning))
                    .on_hover_text(tr().help_detached());
            }
            self.remote_ui(ui);
            ui.add_space(4.0);
            self.table_ui(ui, theme);
            let mut all = self.rows.iter().all(|r| r.selected);
            if ui.checkbox(&mut all, tr().net_select_all()).changed() {
                for r in &mut self.rows {
                    r.selected = all;
                }
            }
            ui.add_space(4.0);
            let current_selected = self.rows.iter().any(|r| r.is_current && r.selected);
            let others_selected = self.rows.iter().any(|r| !r.is_current && r.selected);
            match &mut self.kind {
                Kind::Pull(mode) => {
                    if current_selected {
                        ui.label(tr().net_mode_current());
                        ui.radio_value(mode, PullMode::Merge, tr().pull_merge())
                            .on_hover_text(tr().help_merge());
                        ui.radio_value(mode, PullMode::Rebase, tr().pull_rebase())
                            .on_hover_text(tr().help_rebase());
                        ui.radio_value(mode, PullMode::FastForwardOnly, tr().pull_ff_only())
                            .on_hover_text(tr().help_ff());
                    }
                    if others_selected {
                        ui.label(
                            RichText::new(tr().net_others_ff_only())
                                .small()
                                .color(theme.ui.text_muted),
                        );
                    }
                }
                Kind::Push { force } => {
                    ui.checkbox(force, tr().push_force())
                        .on_hover_text(tr().help_force_lease());
                    if *force {
                        ui.label(RichText::new(tr().push_force_warning()).color(theme.ui.warning));
                    }
                }
            }
            let selected: Vec<&Row> = self.rows.iter().filter(|r| r.selected).collect();
            let valid = !selected.is_empty() && selected.iter().all(|r| r.target(&self.remote).is_some());
            if selected.is_empty() {
                ui.label(RichText::new(tr().net_none_selected()).color(theme.ui.warning));
            } else if !valid {
                ui.label(RichText::new(tr().net_no_branch()).color(theme.ui.warning));
            }
            response = self.buttons(ui, valid, backend);
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
        let dirty = self.rows.iter().any(|r| r.edited);
        if modal.should_close() && !dirty && matches!(response, Response::None) {
            response = Response::Close;
        }
        response
    }

    fn remote_ui(&mut self, ui: &mut egui::Ui) {
        let before = self.remote.clone();
        ui.horizontal(|ui| {
            ui.label(tr().push_remote_label());
            egui::ComboBox::from_id_salt("net-remote")
                .selected_text(self.remote.clone())
                .show_ui(ui, |ui| {
                    for r in &self.info.remotes {
                        ui.selectable_value(&mut self.remote, r.clone(), r);
                    }
                });
        });
        if before != self.remote {
            for row in &mut self.rows {
                row.reset_for(&self.remote);
            }
        }
    }

    fn table_ui(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let is_pull = self.is_pull();
        let known = self
            .info
            .remote_branches
            .get(&self.remote)
            .cloned()
            .unwrap_or_default();
        // Stato calcolato prima della griglia, che prende le righe in prestito mutabile.
        let status: Vec<(Option<Divergence>, bool, bool)> = self
            .rows
            .iter()
            .map(|r| {
                let (d, counting) = self.row_divergence(r);
                let known = r.target(&self.remote).is_some_and(|t| self.known_on_remote(&t));
                (d, counting, known)
            })
            .collect();
        let remote = self.remote.clone();
        // Sotto la tabella ci sono ancora la modalità (o il push forzato), gli avvisi e i pulsanti.
        let height = crate::layout::modal_list_height(ui, TABLE_HEIGHT, 210.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("net-branches")
                        .num_columns(5)
                        .striped(true)
                        .spacing([12.0, 4.0])
                        .show(ui, |ui| {
                            ui.label("");
                            ui.label(RichText::new(tr().net_col_local()).strong());
                            ui.label(RichText::new(tr().net_col_remote()).strong());
                            ui.label(RichText::new(tr().net_col_track()).strong())
                                .on_hover_text(tr().help_set_upstream());
                            ui.label("");
                            ui.end_row();
                            for (i, (row, (d, counting, is_known))) in
                                self.rows.iter_mut().zip(status).enumerate()
                            {
                                ui.push_id(i, |ui| ui.checkbox(&mut row.selected, ""));
                                let mut name = RichText::new(&row.local);
                                if row.is_current {
                                    name = name.strong();
                                }
                                let r = ui.horizontal(|ui| {
                                    ui.label(name);
                                    if row.is_current {
                                        ui.label(
                                            RichText::new(tr().net_current())
                                                .small()
                                                .color(theme.ui.text_muted),
                                        );
                                    }
                                });
                                if let Some(u) = &row.upstream {
                                    r.response.on_hover_text(format!("upstream: {}", u.name));
                                }
                                ui.push_id(("remote", i), |ui| {
                                    ui.horizontal(|ui| {
                                        let edit = ui
                                            .add(
                                                egui::TextEdit::singleline(&mut row.remote_branch)
                                                    .hint_text(row.local.as_str())
                                                    .desired_width(180.0),
                                            )
                                            .text_menu();
                                        if edit.changed() {
                                            row.edited = true;
                                        }
                                        ui.add_enabled_ui(!known.is_empty(), |ui| {
                                            ui.menu_button(crate::icons::Icon::Dropdown.rich(), |ui| {
                                                egui::ScrollArea::vertical().max_height(PICKER_HEIGHT).show(
                                                    ui,
                                                    |ui| {
                                                        for name in &known {
                                                            if ui.button(name).clicked() {
                                                                row.remote_branch.clone_from(name);
                                                                row.edited = true;
                                                                ui.close();
                                                            }
                                                        }
                                                    },
                                                );
                                            })
                                            .response
                                            .on_hover_text(tr().net_pick_branch());
                                        });
                                    });
                                });
                                let is_upstream = row.is_upstream(&remote);
                                ui.push_id(("track", i), |ui| {
                                    if is_upstream {
                                        ui.add_enabled(false, egui::Checkbox::without_text(&mut true));
                                    } else if ui.checkbox(&mut row.track, "").changed() {
                                        row.track_touched = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    status_ui(ui, theme, is_pull, row, d, counting, is_known);
                                });
                                ui.end_row();
                            }
                        });
                });
        });
    }

    fn buttons(&self, ui: &mut egui::Ui, enabled: bool, backend: &Arc<dyn GitBackend>) -> Response {
        let mut response = Response::None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = match self.kind {
                Kind::Pull(_) => "Pull",
                Kind::Push { force: true } => tr().push_forced(),
                Kind::Push { force: false } => "Push",
            };
            if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                response = Response::Start(self.op(backend));
            }
            if ui.button(tr().cancel()).clicked() {
                response = Response::Close;
            }
        });
        response
    }

    fn op(&self, backend: &Arc<dyn GitBackend>) -> Arc<RepoOp<String>> {
        let backend = Arc::clone(backend);
        let remote = self.remote.as_str();
        let selected: Vec<&Row> = self.rows.iter().filter(|r| r.selected).collect();
        let only_current = selected.len() == 1 && selected[0].is_current;
        let set_upstream = |r: &Row| !r.is_upstream(remote) && r.track;
        match self.kind {
            Kind::Pull(mode) => {
                let current = selected.iter().find(|r| r.is_current).map(|r| {
                    let explicit = (!r.is_upstream(remote)).then(|| r.target(remote)).flatten();
                    let options = PullOptions {
                        mode,
                        set_upstream: explicit.is_some() && set_upstream(r),
                        source: explicit,
                    };
                    (r.local.clone(), options)
                });
                if only_current && let Some((_, options)) = current {
                    return harmonia_workspace::ops::pull_op(backend, options);
                }
                let others = selected
                    .iter()
                    .filter(|r| !r.is_current)
                    .map(|r| BranchPair {
                        set_upstream: set_upstream(r),
                        ..r.pair()
                    })
                    .collect();
                harmonia_workspace::ops::pull_branches_op(backend, current, remote.to_owned(), others)
            }
            Kind::Push { force } => {
                if only_current {
                    // Un solo branch: destinazione sempre esplicita, anche quando è l'upstream. Un `git push`
                    // senza argomenti dipende da `push.default`: con `simple` (il default) fallisce se l'upstream
                    // ha un nome diverso dal branch locale.
                    let r = selected[0];
                    let target = r.target(remote);
                    return harmonia_workspace::ops::push_op(
                        backend,
                        PushOptions {
                            force_with_lease: force,
                            set_upstream: target.is_some() && set_upstream(r),
                            target,
                        },
                    );
                }
                let branches = selected
                    .iter()
                    .map(|r| BranchPair {
                        set_upstream: set_upstream(r),
                        ..r.pair()
                    })
                    .collect();
                harmonia_workspace::ops::push_branches_op(backend, remote.to_owned(), branches, force)
            }
        }
    }

    pub fn is_pull(&self) -> bool {
        matches!(self.kind, Kind::Pull(_))
    }
}

/// Ultima colonna: commit da pubblicare/integrare, o perché non si possono contare.
fn status_ui(
    ui: &mut egui::Ui,
    theme: &Theme,
    is_pull: bool,
    row: &Row,
    d: Option<Divergence>,
    counting: bool,
    known: bool,
) {
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.label(RichText::new(text).small().color(theme.ui.text_muted));
    };
    if !known && !row.remote_branch.trim().is_empty() {
        muted(
            ui,
            if is_pull {
                tr().net_unknown_short()
            } else {
                tr().net_new_short()
            },
        );
        return;
    }
    let Some(d) = d else {
        if counting {
            muted(ui, tr().net_counting());
        }
        return;
    };
    // Stesse icone e stesso limite ("N+") della barra laterale e della dashboard.
    let style = ui.style().clone();
    let count = |icon: crate::icons::Icon, n: u32, color| {
        let text = RichText::new(crate::repo_view::count_text(n))
            .family(egui::FontFamily::Monospace)
            .color(color);
        crate::icons::text(&style, icon, text)
    };
    use crate::icons::Icon;
    if is_pull {
        ui.label(count(Icon::Behind, d.behind, theme.status.behind))
            .on_hover_text(tr().commits_to_pull(d.behind as usize));
        if !row.is_current && d.ahead > 0 {
            ui.label(RichText::new(tr().net_not_ff()).small().color(theme.ui.warning));
        }
    } else {
        ui.label(count(Icon::Ahead, d.ahead, theme.status.ahead))
            .on_hover_text(tr().commits_to_push(d.ahead as usize));
        if d.behind > 0 {
            ui.label(count(Icon::Behind, d.behind, theme.ui.warning))
                .on_hover_text(tr().remote_ahead(d.behind as usize));
        }
    }
}
