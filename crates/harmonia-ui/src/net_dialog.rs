use std::collections::BTreeMap;
use std::sync::Arc;

use egui::RichText;
use harmonia_core::repo::{
    Divergence, PullMode, PullOptions, PushOptions, RemoteTarget, RepoHandle, Upstream,
};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;
use harmonia_workspace::bulk::RepoOp;

use crate::task::Task;
use crate::text_menu::TextMenuExt;

const PICKER_HEIGHT: f32 = 300.0;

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

#[derive(Debug)]
pub struct NetDialog {
    kind: Kind,
    info: NetInfo,
    remote: String,
    branch: String,
    set_upstream: bool,
    set_upstream_touched: bool,
    divergence: Option<(RemoteTarget, Option<Divergence>)>,
    divergence_task: Option<(RemoteTarget, Task<Option<Divergence>>)>,
}

impl NetDialog {
    pub fn new(kind: Kind, info: NetInfo) -> Self {
        let (remote, branch) = match info.upstream.as_ref().and_then(Upstream::target) {
            Some(t) => (t.remote, t.branch),
            None => (
                info.preferred.clone().unwrap_or_default(),
                info.branch.clone().unwrap_or_default(),
            ),
        };
        let set_upstream = info.upstream.is_none();
        Self {
            kind,
            info,
            remote,
            branch,
            set_upstream,
            set_upstream_touched: false,
            divergence: None,
            divergence_task: None,
        }
    }

    fn target(&self) -> Option<RemoteTarget> {
        let branch = self.branch.trim();
        (!self.remote.is_empty() && !branch.is_empty())
            .then(|| RemoteTarget::new(self.remote.as_str(), branch))
    }

    fn upstream_target(&self) -> Option<RemoteTarget> {
        self.info.upstream.as_ref().and_then(Upstream::target)
    }

    fn known_on_remote(&self, target: &RemoteTarget) -> bool {
        self.info
            .remote_branches
            .get(&target.remote)
            .is_some_and(|b| b.contains(&target.branch))
    }

    fn divergence_for(
        &mut self,
        target: &RemoteTarget,
        backend: &Arc<dyn GitBackend>,
        ctx: &egui::Context,
    ) -> Option<Divergence> {
        if self.upstream_target().as_ref() == Some(target) {
            return self.info.upstream.as_ref().and_then(|u| u.divergence);
        }
        if let Some((t, task)) = &self.divergence_task
            && let Some(d) = task.take()
        {
            self.divergence = Some((t.clone(), d));
            self.divergence_task = None;
        }
        if let Some((t, d)) = &self.divergence
            && t == target
        {
            return *d;
        }
        let running = self.divergence_task.as_ref().is_some_and(|(t, _)| t == target);
        if !running
            && self.known_on_remote(target)
            && let Some(handle) = self.info.handle.clone()
        {
            let backend = Arc::clone(backend);
            let other = format!("refs/remotes/{}", target.full_name());
            let task = Task::spawn("net-divergence", ctx, move || {
                backend.divergence_between(&handle, "HEAD", &other)
            });
            self.divergence_task = Some((target.clone(), task));
        }
        None
    }

    fn counting(&self, target: &RemoteTarget) -> bool {
        self.divergence_task.as_ref().is_some_and(|(t, _)| t == target)
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
        backend: &Arc<dyn GitBackend>,
        repo_name: &str,
    ) -> Response {
        let mut response = Response::None;
        let modal = egui::Modal::new(egui::Id::unique("net-dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            let is_pull = matches!(self.kind, Kind::Pull(_));
            ui.heading(if is_pull {
                tr().pull_of(repo_name)
            } else {
                tr().push_of(repo_name)
            });
            if let Kind::Pull(mode) = &mut self.kind {
                ui.radio_value(mode, PullMode::Merge, tr().pull_merge())
                    .on_hover_text(tr().help_merge());
                ui.radio_value(mode, PullMode::Rebase, tr().pull_rebase())
                    .on_hover_text(tr().help_rebase());
                ui.radio_value(mode, PullMode::FastForwardOnly, tr().pull_ff_only())
                    .on_hover_text(tr().help_ff());
                ui.add_space(6.0);
            }
            let Some(local) = self.info.branch.clone() else {
                ui.label(tr().push_detached()).on_hover_text(tr().help_detached());
                response = self.buttons(ui, None, backend);
                return;
            };
            if self.info.remotes.is_empty() {
                ui.label(tr().push_no_remote());
                response = self.buttons(ui, None, backend);
                return;
            }
            self.target_ui(ui, theme, &local);
            let target = self.target();
            let upstream = self.upstream_target();
            let is_upstream = target.is_some() && target == upstream;
            match &target {
                None => {
                    ui.label(RichText::new(tr().net_no_branch()).color(theme.ui.warning));
                }
                Some(t) => {
                    let arrow = if is_pull {
                        format!("{} → {local}", t.full_name())
                    } else {
                        format!("{local} → {}", t.full_name())
                    };
                    ui.label(arrow).on_hover_text(tr().help_upstream());
                    if !is_upstream && let Some(u) = &self.info.upstream {
                        ui.label(
                            RichText::new(tr().net_differs_from_upstream(&u.name)).color(theme.ui.warning),
                        );
                    }
                    self.divergence_ui(ui, theme, t, is_pull, backend);
                    if !is_upstream {
                        let r = ui
                            .checkbox(&mut self.set_upstream, tr().net_set_upstream())
                            .on_hover_text(tr().help_set_upstream());
                        if r.changed() {
                            self.set_upstream_touched = true;
                        }
                    }
                }
            }
            if let Kind::Push { force } = &mut self.kind {
                ui.checkbox(force, tr().push_force())
                    .on_hover_text(tr().help_force_lease());
                if *force {
                    ui.label(RichText::new(tr().push_force_warning()).strong());
                }
            }
            let start = target.map(|t| (t, is_upstream));
            response = self.buttons(ui, start, backend);
        });
        if modal.should_close() && matches!(response, Response::None) {
            response = Response::Close;
        }
        response
    }

    fn target_ui(&mut self, ui: &mut egui::Ui, theme: &Theme, local: &str) {
        let before = self.target();
        egui::Grid::new("net-target").num_columns(2).show(ui, |ui| {
            ui.label(tr().push_remote_label());
            egui::ComboBox::from_id_salt("net-remote")
                .selected_text(self.remote.clone())
                .show_ui(ui, |ui| {
                    for r in &self.info.remotes {
                        ui.selectable_value(&mut self.remote, r.clone(), r);
                    }
                });
            ui.end_row();
            ui.label(tr().net_branch_label());
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.branch)
                        .hint_text(local)
                        .desired_width(240.0),
                )
                .text_menu();
                let known = self
                    .info
                    .remote_branches
                    .get(&self.remote)
                    .cloned()
                    .unwrap_or_default();
                ui.add_enabled_ui(!known.is_empty(), |ui| {
                    ui.menu_button(crate::icons::Icon::Dropdown.text(), |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(PICKER_HEIGHT)
                            .show(ui, |ui| {
                                for name in &known {
                                    if ui.button(name).clicked() {
                                        self.branch.clone_from(name);
                                        ui.close();
                                    }
                                }
                            });
                    })
                    .response
                    .on_hover_text(tr().net_pick_branch());
                });
            });
            ui.end_row();
        });
        let after = self.target();
        if before != after && !self.set_upstream_touched {
            self.set_upstream = self.info.upstream.is_none();
        }
        if let Some(t) = &after
            && !self.known_on_remote(t)
        {
            let note = if matches!(self.kind, Kind::Pull(_)) {
                tr().net_unknown_remote_branch()
            } else {
                tr().net_new_remote_branch()
            };
            ui.label(RichText::new(note).small().color(theme.ui.text_muted));
        }
    }

    fn divergence_ui(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        target: &RemoteTarget,
        is_pull: bool,
        backend: &Arc<dyn GitBackend>,
    ) {
        let d = self.divergence_for(target, backend, ui.ctx());
        match d {
            Some(d) if is_pull => {
                ui.label(RichText::new(tr().commits_to_pull(d.behind as usize)).color(theme.status.behind));
            }
            Some(d) => {
                ui.label(RichText::new(tr().commits_to_push(d.ahead as usize)).color(theme.status.ahead));
                if d.behind > 0 {
                    ui.label(RichText::new(tr().remote_ahead(d.behind as usize)).color(theme.ui.warning));
                }
            }
            None if self.counting(target) => {
                ui.label(
                    RichText::new(tr().net_counting())
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
            None => {}
        }
    }

    fn buttons(
        &self,
        ui: &mut egui::Ui,
        start: Option<(RemoteTarget, bool)>,
        backend: &Arc<dyn GitBackend>,
    ) -> Response {
        let mut response = Response::None;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = match self.kind {
                Kind::Pull(_) => "Pull",
                Kind::Push { force: true } => tr().push_forced(),
                Kind::Push { force: false } => "Push",
            };
            if ui
                .add_enabled(start.is_some(), egui::Button::new(label))
                .clicked()
                && let Some((target, is_upstream)) = start
            {
                response = Response::Start(self.op(target, is_upstream, backend));
            }
            if ui.button(tr().cancel()).clicked() {
                response = Response::Close;
            }
        });
        response
    }

    fn op(
        &self,
        target: RemoteTarget,
        is_upstream: bool,
        backend: &Arc<dyn GitBackend>,
    ) -> Arc<RepoOp<String>> {
        let backend = Arc::clone(backend);
        let explicit = (!is_upstream).then_some(target);
        let set_upstream = explicit.is_some() && self.set_upstream;
        match self.kind {
            Kind::Pull(mode) => harmonia_workspace::ops::pull_op(
                backend,
                PullOptions {
                    mode,
                    source: explicit,
                    set_upstream,
                },
            ),
            Kind::Push { force } => harmonia_workspace::ops::push_op(
                backend,
                PushOptions {
                    force_with_lease: force,
                    target: explicit,
                    set_upstream,
                },
            ),
        }
    }

    pub fn is_pull(&self) -> bool {
        matches!(self.kind, Kind::Pull(_))
    }
}
