//! Finestra delle operazioni di massa: parametri, ambito (selezione o tutto il workspace), anteprima per repo e
//! conferma. L'anteprima usa lo stato già letto dalla dashboard (nessuna I/O) e rispecchia le regole delle
//! operazioni in `harmonia_workspace::coordinated`; l'esito reale arriva nel report.

use harmonia_i18n::tr;
use std::path::Path;
use std::sync::Arc;

use crate::text_menu::{TextMenuExt, focus_on_open, submitted};
use egui::RichText;
use egui_extras::{Column, TableBuilder};
use harmonia_core::repo::{Head, PullMode};
use harmonia_git::GitBackend;
use harmonia_theme::Theme;
use harmonia_workspace::RepoEntry;
use harmonia_workspace::bulk::RepoOp;
use harmonia_workspace::coordinated::{self, MissingBranch};
use harmonia_workspace::model::Identity;
use harmonia_workspace::ops::RepoSnapshot;

/// Operazioni disponibili.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkKind {
    CreateBranch,
    Checkout,
    DeleteBranch,
    Merge,
    PullAll,
    PushAll,
    StageAll,
    Commit,
    Tag,
    DeleteTag,
    Clone,
    Command,
    AddRemote,
    Identity,
}

impl BulkKind {
    pub const MENU: [BulkKind; 14] = [
        Self::CreateBranch,
        Self::Checkout,
        Self::DeleteBranch,
        Self::Merge,
        Self::PullAll,
        Self::PushAll,
        Self::StageAll,
        Self::Commit,
        Self::Tag,
        Self::DeleteTag,
        Self::Clone,
        Self::AddRemote,
        Self::Identity,
        Self::Command,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::CreateBranch => tr().bulk_create_branch(),
            Self::Checkout => tr().bulk_checkout_branch(),
            Self::DeleteBranch => tr().bulk_delete_branch(),
            Self::Merge => tr().bulk_merge(),
            Self::PullAll => "Pull",
            Self::PushAll => "Push",
            Self::StageAll => tr().bulk_stage_all(),
            Self::Commit => tr().bulk_commit(),
            Self::Tag => tr().bulk_tag(),
            Self::DeleteTag => tr().bulk_delete_tag(),
            Self::Clone => tr().bulk_clone_missing(),
            Self::Command => tr().bulk_run_command(),
            Self::AddRemote => tr().bulk_add_remote(),
            Self::Identity => tr().bulk_identity(),
        }
    }

    /// Le letture non servono: tutte queste operazioni scrivono (o lanciano comandi) nel repo.
    fn exclusive(self) -> bool {
        true
    }
}

/// Esito previsto per un repo.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Plan {
    Run(String),
    Skip(String),
    Unknown,
}

#[derive(Debug)]
pub struct BulkDialog {
    pub kind: BulkKind,
    targets: Vec<RepoEntry>,
    /// Per ogni repo: (il percorso esiste, è una cartella). Per il clone una cartella vuota vale come assente. Letto all'apertura e non a ogni frame dell'anteprima.
    on_disk: Vec<(bool, bool)>,
    scope: String,
    name: String,
    message: String,
    checkout: bool,
    missing: MissingBranch,
    skip_dirty: bool,
    force: bool,
    no_ff: bool,
    /// Merge: in caso di conflitti lascia il merge in corso invece di annullarlo.
    keep_conflicts: bool,
    pull_mode: PullMode,
    set_upstream: bool,
    signoff: bool,
    push_tag: bool,
    /// Elimina tag: anche sul remote.
    delete_remote: bool,
    command: String,
    recent_commands: Vec<String>,
    url_template: String,
    fetch_after: bool,
    remote: Option<String>,
    remotes: Vec<String>,
    /// Identità del workspace: proposta in «Imposta identità», scritta nei repo clonati.
    identity: Option<Identity>,
    identity_name: String,
    identity_email: String,
    remember_identity: bool,
    /// Testo dei campi all'apertura ([`Self::texts`]).
    initial: Option<[String; 6]>,
}

/// Operazione pronta da avviare.
pub struct Launch {
    pub label: String,
    pub repos: Vec<RepoEntry>,
    pub exclusive: bool,
    pub op: Arc<RepoOp<String>>,
    /// Comando da ricordare tra i recenti.
    pub command: Option<String>,
    /// Identità da salvare nel workspace.
    pub identity: Option<Identity>,
}

impl BulkDialog {
    pub fn new(kind: BulkKind, targets: Vec<RepoEntry>, scope: String, recent_commands: Vec<String>) -> Self {
        let on_disk = targets
            .iter()
            .map(|e| match std::fs::metadata(&e.path) {
                Ok(_) if kind == BulkKind::Clone && coordinated::can_clone_into(&e.path) => (false, true),
                Ok(m) => (true, m.is_dir()),
                Err(_) => (false, false),
            })
            .collect();
        Self {
            kind,
            targets,
            on_disk,
            scope,
            name: String::new(),
            message: String::new(),
            checkout: true,
            missing: MissingBranch::Skip,
            skip_dirty: crate::prefs::get().skip_dirty,
            force: false,
            no_ff: false,
            keep_conflicts: false,
            pull_mode: crate::prefs::get().pull_mode,
            set_upstream: true,
            signoff: crate::prefs::get().signoff,
            push_tag: true,
            delete_remote: false,
            command: recent_commands.first().cloned().unwrap_or_default(),
            recent_commands,
            url_template: String::new(),
            fetch_after: true,
            remote: None,
            remotes: Vec::new(),
            identity: None,
            identity_name: String::new(),
            identity_email: String::new(),
            remember_identity: true,
            initial: None,
        }
    }

    fn texts(&self) -> [&String; 6] {
        [
            &self.name,
            &self.message,
            &self.command,
            &self.url_template,
            &self.identity_name,
            &self.identity_email,
        ]
    }

    /// L'utente ha scritto qualcosa.
    fn dirty(&self) -> bool {
        self.initial
            .as_ref()
            .is_some_and(|initial| self.texts().into_iter().ne(initial))
    }

    /// Identità del workspace, proposta nei campi.
    pub fn with_identity(mut self, workspace: Option<Identity>) -> Self {
        if let Some(i) = &workspace {
            self.identity_name.clone_from(&i.name);
            self.identity_email.clone_from(&i.email);
        }
        self.identity = workspace;
        self
    }

    fn typed_identity(&self) -> Identity {
        Identity {
            name: self.identity_name.trim().to_owned(),
            email: self.identity_email.trim().to_owned(),
        }
    }

    pub fn with_remotes(mut self, remotes: Vec<String>) -> Self {
        self.remotes = remotes;
        self
    }

    pub fn set_name(&mut self, name: &str) {
        self.name = name.to_owned();
    }

    /// Il nome scritto è accettabile per git (branch, tag o remote, secondo l'operazione).
    fn valid_name(&self) -> bool {
        let n = self.name.trim();
        crate::repo_view::valid_branch_name(n) && (self.kind != BulkKind::AddRemote || !n.contains('/'))
    }

    fn valid(&self) -> bool {
        match self.kind {
            BulkKind::CreateBranch
            | BulkKind::Checkout
            | BulkKind::DeleteBranch
            | BulkKind::Merge
            | BulkKind::Tag
            | BulkKind::DeleteTag => self.valid_name(),
            BulkKind::Commit => !self.message.trim().is_empty(),
            BulkKind::Command => !self.command.trim().is_empty(),
            BulkKind::Identity => self.typed_identity().is_valid(),
            BulkKind::AddRemote => self.valid_name() && !self.url_template.trim().is_empty(),
            BulkKind::PullAll | BulkKind::PushAll | BulkKind::StageAll | BulkKind::Clone => true,
        }
    }

    /// Previsione per un repo, con le stesse regole delle operazioni reali.
    fn plan(&self, entry: &RepoEntry, (exists, is_dir): (bool, bool), snap: Option<&RepoSnapshot>) -> Plan {
        if self.kind == BulkKind::Clone {
            return match (&entry.url, exists) {
                (None, _) => Plan::Skip(tr().out_no_url().into()),
                (Some(_), true) => Plan::Skip(tr().plan_already_present().into()),
                (Some(url), false) => Plan::Run(tr().plan_clone_from(url)),
            };
        }
        if self.kind == BulkKind::Identity {
            // La configurazione dei repo non è nello stato letto dalla dashboard: lo dirà il report.
            return if is_dir {
                Plan::Run(tr().plan_identity_check().into())
            } else {
                Plan::Skip(tr().out_missing_folder().into())
            };
        }
        if self.kind == BulkKind::Command {
            return if is_dir {
                Plan::Run(self.command.trim().to_owned())
            } else {
                Plan::Skip(tr().out_missing_folder().into())
            };
        }
        let Some(s) = snap else {
            return if exists {
                Plan::Unknown
            } else {
                Plan::Skip(tr().out_missing_folder().into())
            };
        };
        let st = &s.status;
        let name = self.name.trim();
        let current = st.head.branch_name();
        let busy = st.in_progress.is_some() || st.conflicts() > 0;
        match self.kind {
            BulkKind::CreateBranch => {
                if s.names.has_local(name) {
                    Plan::Skip(tr().plan_exists().into())
                } else if matches!(st.head, Head::Unborn { .. }) {
                    Plan::Skip(tr().out_no_commits_repo().into())
                } else {
                    Plan::Run(tr().plan_from(&s.branch(), self.checkout))
                }
            }
            BulkKind::Checkout => {
                if current == Some(name) {
                    Plan::Skip(tr().out_already_active().into())
                } else if busy {
                    Plan::Skip(tr().out_operation_or_conflicts().into())
                } else if self.skip_dirty && st.is_dirty() {
                    Plan::Skip(tr().out_local_changes().into())
                } else if s.names.has_local(name) {
                    Plan::Run(format!("{} → {name}", s.branch()))
                } else if s.names.has_remote(name) {
                    Plan::Run(tr().out_created_from_remote().into())
                } else if self.missing == MissingBranch::CreateFromHead {
                    Plan::Run(tr().plan_created_from(&s.branch()))
                } else {
                    Plan::Skip(tr().out_branch_missing().into())
                }
            }
            BulkKind::DeleteBranch => {
                if current == Some(name) {
                    Plan::Skip(tr().out_current_branch().into())
                } else if !s.names.has_local(name) {
                    Plan::Skip(tr().out_branch_missing().into())
                } else if self.force {
                    Plan::Run(tr().plan_deleted_unmerged().into())
                } else {
                    Plan::Run(tr().plan_deleted_if_merged().into())
                }
            }
            BulkKind::Merge => match (&st.head, coordinated::merge_source(&s.names, name)) {
                (Head::Detached(_), _) => Plan::Skip(tr().out_detached_head().into()),
                (Head::Unborn { .. }, _) => Plan::Skip(tr().out_no_commits_repo().into()),
                (_, None) => Plan::Skip(tr().out_branch_missing().into()),
                (_, Some(source)) if current == Some(source.as_str()) => {
                    Plan::Skip(tr().out_current_branch().into())
                }
                _ if busy => Plan::Skip(tr().out_operation_or_conflicts().into()),
                _ if self.skip_dirty && st.is_dirty() => Plan::Skip(tr().out_local_changes().into()),
                (_, Some(source)) => Plan::Run(tr().plan_merge_into(&source, &s.branch(), self.no_ff)),
            },
            BulkKind::PullAll => {
                let missing = self.remote.as_ref().filter(|r| !s.names.remotes.contains(r));
                if matches!(st.head, Head::Detached(_)) {
                    Plan::Skip(tr().out_detached_head().into())
                } else if let Some(r) = missing {
                    Plan::Skip(tr().out_remote_missing(r))
                } else if self.remote.is_none() && st.upstream.is_none() {
                    Plan::Skip(tr().out_no_upstream().into())
                } else if busy {
                    Plan::Skip(tr().out_operation_or_conflicts().into())
                } else if self.skip_dirty && st.is_dirty() {
                    Plan::Skip(tr().out_local_changes().into())
                } else if let Some(r) = &self.remote {
                    Plan::Run(tr().plan_pull_from(&format!("{r}/{}", s.branch())))
                } else {
                    let behind = st
                        .upstream
                        .as_ref()
                        .and_then(|u| u.divergence)
                        .map_or(0, |d| d.behind);
                    Plan::Run(if behind > 0 {
                        tr().plan_to_integrate(behind)
                    } else {
                        "pull".into()
                    })
                }
            }
            BulkKind::PushAll => match (&st.head, &st.upstream, &self.remote) {
                (Head::Detached(_), _, _) => Plan::Skip(tr().out_detached_head().into()),
                (Head::Unborn { .. }, _, _) => Plan::Skip(tr().out_no_commit().into()),
                (_, _, Some(r)) if !s.names.remotes.contains(r) => Plan::Skip(tr().out_remote_missing(r)),
                (_, _, Some(r)) => {
                    Plan::Run(tr().plan_push_as(&format!("{r}/{}", s.branch()), self.set_upstream))
                }
                (_, Some(u), None) => {
                    let ahead = u.divergence.map_or(0, |d| d.ahead);
                    Plan::Run(if ahead > 0 {
                        tr().plan_push_commits(ahead, &u.name)
                    } else {
                        tr().plan_nothing_new(&u.name)
                    })
                }
                (_, None, None) if !self.set_upstream => Plan::Skip(tr().out_no_upstream().into()),
                (_, None, None) => match s.names.preferred_remote() {
                    Some(r) => Plan::Run(tr().plan_new_upstream(r, &s.branch())),
                    None => Plan::Skip(tr().plan_no_remote().into()),
                },
            },
            BulkKind::StageAll => {
                let unstaged = st.files.iter().filter(|f| f.unstaged.is_some()).count();
                if busy {
                    Plan::Skip(tr().out_operation_or_conflicts().into())
                } else if unstaged == 0 {
                    Plan::Skip(tr().out_nothing_to_stage().into())
                } else {
                    Plan::Run(tr().n_files_to_stage(unstaged))
                }
            }
            BulkKind::Commit => {
                let staged = st.files.iter().filter(|f| f.staged.is_some()).count();
                if st.conflicts() > 0 {
                    Plan::Skip(tr().out_conflicts_to_resolve().into())
                } else if staged == 0 {
                    Plan::Skip(tr().out_nothing_staged().into())
                } else {
                    Plan::Run(tr().n_staged_files(staged))
                }
            }
            BulkKind::Tag => {
                if s.names.has_tag(name) {
                    Plan::Skip(tr().out_tag_exists().into())
                } else if matches!(st.head, Head::Unborn { .. }) {
                    Plan::Skip(tr().out_no_commits_repo().into())
                } else {
                    let push = if self.push_tag {
                        s.names.preferred_remote().map(|r| tr().plan_push_to(r))
                    } else {
                        None
                    };
                    Plan::Run(tr().plan_tag_on(&s.branch(), &push.unwrap_or_default()))
                }
            }
            BulkKind::DeleteTag => {
                if !s.names.has_tag(name) {
                    Plan::Skip(tr().plan_tag_missing().into())
                } else if self.delete_remote && s.names.preferred_remote().is_some() {
                    Plan::Run(tr().plan_tag_deleted_remote().into())
                } else {
                    Plan::Run(tr().plan_tag_deleted().into())
                }
            }
            BulkKind::AddRemote => {
                if s.names.remotes.iter().any(|r| r == name) {
                    Plan::Skip(tr().out_remote_exists().into())
                } else {
                    Plan::Run(coordinated::remote_url(&self.url_template, entry))
                }
            }
            BulkKind::Clone | BulkKind::Command | BulkKind::Identity => Plan::Unknown,
        }
    }

    fn remote_ui(&mut self, ui: &mut egui::Ui) {
        if self.remotes.is_empty() {
            return;
        }
        let selected = self
            .remote
            .clone()
            .unwrap_or_else(|| tr().bulk_remote_upstream().to_owned());
        ui.horizontal(|ui| {
            ui.label(tr().push_remote_label());
            egui::ComboBox::from_id_salt("bulk-remote")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.remote, None, tr().bulk_remote_upstream());
                    for r in &self.remotes {
                        ui.selectable_value(&mut self.remote, Some(r.clone()), r);
                    }
                });
        });
        if self.remote.is_some() {
            ui.label(RichText::new(tr().bulk_remote_note()).small());
        }
    }

    /// Parametri dell'operazione. `true` se in un campo si è premuto Invio per confermare: non vale per eliminare né
    /// per eseguire un comando in tutti i repo, che chiedono un clic.
    fn params(&mut self, ui: &mut egui::Ui, theme: &Theme) -> bool {
        let mut enter = false;
        let warn = |ui: &mut egui::Ui, text: &str| {
            ui.label(RichText::new(text).color(theme.ui.warning));
        };
        // Con un nome non valido il pulsante resta spento: si dice perché.
        let name_note = |ui: &mut egui::Ui, name: &str, valid: bool| {
            if !name.trim().is_empty() && !valid {
                ui.label(
                    RichText::new(tr().branch_invalid_name())
                        .small()
                        .color(theme.ui.warning),
                );
            }
        };
        match self.kind {
            BulkKind::CreateBranch => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("feature/JIRA-123")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                enter = submitted(&edit);
                name_note(ui, &self.name, self.valid_name());
                ui.checkbox(&mut self.checkout, tr().bulk_checkout_new());
                ui.label(RichText::new(tr().bulk_branch_from_current()).small());
            }
            BulkKind::Checkout => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("feature/JIRA-123")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                enter = submitted(&edit);
                name_note(ui, &self.name, self.valid_name());
                ui.label(tr().bulk_missing_branch());
                ui.radio_value(&mut self.missing, MissingBranch::Skip, tr().bulk_missing_skip());
                ui.radio_value(
                    &mut self.missing,
                    MissingBranch::CreateFromHead,
                    tr().bulk_missing_create(),
                );
                ui.checkbox(&mut self.skip_dirty, tr().bulk_skip_dirty());
            }
            BulkKind::DeleteBranch => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("feature/JIRA-123")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                name_note(ui, &self.name, self.valid_name());
                ui.label(RichText::new(tr().bulk_delete_note()).small());
                ui.checkbox(&mut self.force, tr().bulk_force_delete())
                    .on_hover_text(tr().help_force_delete());
                if self.force {
                    warn(ui, tr().bulk_force_delete_warning());
                }
            }
            BulkKind::Merge => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("develop")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                enter = submitted(&edit);
                name_note(ui, &self.name, self.valid_name());
                ui.label(RichText::new(tr().bulk_merge_note()).small());
                ui.checkbox(&mut self.no_ff, tr().bulk_merge_no_ff())
                    .on_hover_text(tr().help_merge());
                ui.checkbox(&mut self.skip_dirty, tr().bulk_skip_dirty());
                ui.checkbox(&mut self.keep_conflicts, tr().bulk_merge_keep_conflicts());
                if self.keep_conflicts {
                    warn(ui, tr().bulk_merge_keep_warning());
                } else {
                    ui.label(RichText::new(tr().bulk_merge_conflicts_note()).small());
                }
            }
            BulkKind::PullAll => {
                ui.radio_value(&mut self.pull_mode, PullMode::Merge, "Merge")
                    .on_hover_text(tr().help_merge());
                ui.radio_value(&mut self.pull_mode, PullMode::Rebase, "Rebase")
                    .on_hover_text(tr().help_rebase());
                ui.radio_value(
                    &mut self.pull_mode,
                    PullMode::FastForwardOnly,
                    tr().bulk_ff_only(),
                )
                .on_hover_text(tr().help_ff());
                ui.checkbox(&mut self.skip_dirty, tr().bulk_skip_dirty());
                self.remote_ui(ui);
            }
            BulkKind::PushAll => {
                self.remote_ui(ui);
                let label = if self.remote.is_some() {
                    tr().net_set_upstream()
                } else {
                    tr().bulk_set_upstream()
                };
                ui.checkbox(&mut self.set_upstream, label)
                    .on_hover_text(tr().help_set_upstream());
                ui.label(RichText::new(tr().bulk_push_never_forced()).small());
            }
            BulkKind::StageAll => {
                ui.label(RichText::new(tr().bulk_stage_all_note()).small());
            }
            BulkKind::Commit => {
                let edit = ui
                    .add(
                        egui::TextEdit::multiline(&mut self.message)
                            .hint_text(tr().bulk_commit_message_hint())
                            .desired_rows(3)
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                ui.checkbox(&mut self.signoff, "Sign-off")
                    .on_hover_text(tr().help_signoff());
                ui.label(RichText::new(tr().bulk_commit_note()).small());
            }
            BulkKind::Tag => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("v1.4.0")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                enter = submitted(&edit);
                name_note(ui, &self.name, self.valid_name());
                ui.add(
                    egui::TextEdit::multiline(&mut self.message)
                        .hint_text(tr().bulk_tag_message_hint())
                        .desired_rows(2)
                        .desired_width(400.0),
                )
                .text_menu()
                .on_hover_text(tr().help_tag_annotated());
                ui.checkbox(&mut self.push_tag, tr().bulk_push_tag());
            }
            BulkKind::DeleteTag => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("v1.4.0")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                name_note(ui, &self.name, self.valid_name());
                ui.label(RichText::new(tr().bulk_delete_tag_note()).small());
                ui.checkbox(&mut self.delete_remote, tr().bulk_delete_tag_remote());
                if self.delete_remote {
                    warn(ui, tr().tag_delete_remote_warning());
                }
            }
            BulkKind::Clone => {
                ui.label(RichText::new(tr().bulk_clone_note()).small());
            }
            BulkKind::AddRemote => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("upstream")
                            .desired_width(400.0),
                    )
                    .text_menu();
                focus_on_open(&edit);
                enter = submitted(&edit);
                name_note(ui, &self.name, self.valid_name());
                let url = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.url_template)
                            .hint_text("git@github.com:acme-fork/{repo}.git")
                            .desired_width(400.0)
                            .font(egui::TextStyle::Monospace),
                    )
                    .text_menu();
                enter |= submitted(&url);
                ui.label(RichText::new(tr().bulk_remote_template_note()).small());
                ui.checkbox(&mut self.fetch_after, tr().remote_fetch_after());
            }
            BulkKind::Identity => {
                egui::Grid::new("bulk-identity").num_columns(2).show(ui, |ui| {
                    ui.label(tr().bulk_identity_name());
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.identity_name)
                                .hint_text("Ada Lovelace")
                                .desired_width(320.0),
                        )
                        .text_menu();
                    focus_on_open(&edit);
                    enter |= submitted(&edit);
                    ui.end_row();
                    ui.label(tr().bulk_identity_email());
                    let edit = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.identity_email)
                                .hint_text("ada@example.com")
                                .desired_width(320.0),
                        )
                        .text_menu();
                    enter |= submitted(&edit);
                    ui.end_row();
                });
                ui.label(RichText::new(tr().bulk_identity_note()).small());
                ui.checkbox(&mut self.remember_identity, tr().bulk_identity_remember());
            }
            BulkKind::Command => {
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.command)
                            .hint_text(tr().bulk_command_hint())
                            .desired_width(400.0)
                            .font(egui::TextStyle::Monospace),
                    )
                    .text_menu();
                focus_on_open(&edit);
                if !self.recent_commands.is_empty() {
                    egui::ComboBox::from_id_salt("recent-commands")
                        .selected_text(tr().bulk_recent())
                        .show_ui(ui, |ui| {
                            for c in &self.recent_commands {
                                ui.selectable_value(&mut self.command, c.clone(), c);
                            }
                        });
                }
                warn(ui, tr().bulk_command_warning());
            }
        }
        enter
    }

    fn launch(&self, backend: Arc<dyn GitBackend>, repos: Vec<RepoEntry>) -> Launch {
        let name = self.name.trim().to_owned();
        let message = self.message.trim().to_owned();
        let (label, op, command) = match self.kind {
            BulkKind::CreateBranch => (
                tr().bulk_label_create(&name),
                coordinated::create_branch_op(backend, name, None, self.checkout),
                None,
            ),
            BulkKind::Checkout => (
                format!("Checkout {name}"),
                coordinated::checkout_op(backend, name, self.missing, self.skip_dirty),
                None,
            ),
            BulkKind::DeleteBranch => (
                tr().bulk_label_delete(&name),
                coordinated::delete_branch_op(backend, name, self.force),
                None,
            ),
            BulkKind::Merge => (
                tr().bulk_label_merge(&name),
                coordinated::merge_op(backend, name, self.no_ff, self.skip_dirty, self.keep_conflicts),
                None,
            ),
            BulkKind::PullAll => (
                "Pull".to_owned(),
                coordinated::pull_all_op(backend, self.pull_mode, self.skip_dirty, self.remote.clone()),
                None,
            ),
            BulkKind::PushAll => (
                "Push".to_owned(),
                coordinated::push_all_op(backend, self.set_upstream, self.remote.clone()),
                None,
            ),
            BulkKind::StageAll => (
                tr().bulk_stage_all().to_owned(),
                coordinated::stage_all_op(backend),
                None,
            ),
            BulkKind::Commit => (
                "Commit".to_owned(),
                coordinated::commit_op(backend, message, self.signoff),
                None,
            ),
            BulkKind::Tag => {
                let msg = (!message.is_empty()).then_some(message);
                (
                    format!("Tag {name}"),
                    coordinated::tag_op(backend, name, msg, self.push_tag),
                    None,
                )
            }
            BulkKind::DeleteTag => (
                tr().tag_delete_title(&name),
                coordinated::delete_tag_op(backend, name, self.delete_remote),
                None,
            ),
            BulkKind::Clone => (
                tr().clone_label().to_owned(),
                coordinated::clone_op(backend, self.identity.clone()),
                None,
            ),
            BulkKind::Identity => (
                tr().bulk_identity().to_owned(),
                coordinated::identity_op(backend, self.typed_identity()),
                None,
            ),
            BulkKind::AddRemote => (
                tr().bulk_label_add_remote(&name),
                coordinated::add_remote_op(
                    backend,
                    name,
                    self.url_template.trim().to_owned(),
                    self.fetch_after,
                ),
                None,
            ),
            BulkKind::Command => {
                let cmd = self.command.trim().to_owned();
                (
                    tr().bulk_label_command(&cmd),
                    coordinated::command_op(cmd.clone()),
                    Some(cmd),
                )
            }
        };
        Launch {
            label,
            repos,
            exclusive: self.kind.exclusive(),
            op,
            command,
            identity: (self.kind == BulkKind::Identity && self.remember_identity)
                .then(|| self.typed_identity()),
        }
    }

    /// Disegna la finestra. `Some(Some(launch))`: avvia; `Some(None)`: chiudi; `None`: resta aperta.
    pub fn show<'a>(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
        backend: &Arc<dyn GitBackend>,
        snapshot: &dyn Fn(&Path) -> Option<&'a RepoSnapshot>,
    ) -> Option<Option<Launch>> {
        if self.initial.is_none() {
            self.initial = Some(self.texts().map(Clone::clone));
        }
        let mut result = None;
        let modal = egui::Modal::new(egui::Id::unique("bulk-dialog")).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.heading(self.kind.title());
            ui.label(RichText::new(&self.scope).color(theme.ui.text_muted));
            ui.add_space(4.0);
            let enter = self.params(ui, theme);
            ui.separator();

            // Stato letto a ogni frame: l'anteprima resta valida se un repo cambia con la finestra aperta.
            let plans: Vec<Plan> = self
                .targets
                .iter()
                .zip(&self.on_disk)
                .map(|(e, &disk)| self.plan(e, disk, snapshot(&e.path)))
                .collect();
            let runs = plans.iter().filter(|p| matches!(p, Plan::Run(_))).count();
            let skips = plans.iter().filter(|p| matches!(p, Plan::Skip(_))).count();
            let unknown = plans.len() - runs - skips;
            let mut summary = tr().bulk_preview_summary(runs, skips);
            if unknown > 0 {
                summary.push_str(&tr().bulk_preview_loading(unknown));
            }
            ui.label(RichText::new(summary).strong());
            if unknown > 0 {
                ui.label(RichText::new(tr().bulk_wait_status()).color(theme.ui.warning));
            }
            let row_h = ui.spacing().interact_size.y;
            let height = crate::layout::modal_list_height(ui, 260.0, 50.0);
            ui.push_id("bulk-preview", |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .max_scroll_height(height)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::initial(200.0).clip(true))
                    .column(Column::exact(70.0))
                    .column(Column::remainder().clip(true))
                    .body(|body| {
                        body.rows(row_h, self.targets.len(), |mut row| {
                            let i = row.index();
                            let entry = &self.targets[i];
                            let (tag, color, text) = match &plans[i] {
                                Plan::Run(t) => (tr().plan_runs(), theme.status.ok, t.clone()),
                                Plan::Skip(t) => (tr().plan_skips(), theme.ui.warning, t.clone()),
                                Plan::Unknown => ("?", theme.ui.text_muted, tr().plan_unknown().into()),
                            };
                            row.col(|ui| {
                                ui.label(entry.name());
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(tag).small().strong().color(color));
                            });
                            row.col(|ui| {
                                ui.add(egui::Label::new(text).truncate());
                            });
                        });
                    });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let go = tr().bulk_run_on(runs);
                let ready = self.valid() && runs > 0 && unknown == 0;
                if ui.add_enabled(ready, egui::Button::new(go)).clicked() || (ready && enter) {
                    // Tutti i repo, anche quelli che l'anteprima salta: il report li elenca con il motivo e
                    // l'operazione ricontrolla comunque lo stato reale (che può essere cambiato nel frattempo).
                    let repos = self.targets.clone();
                    result = Some(Some(self.launch(Arc::clone(backend), repos)));
                }
                if ui.button(tr().cancel()).clicked() {
                    result = Some(None);
                }
            });
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
        if modal.should_close() && result.is_none() && !self.dirty() {
            result = Some(None);
        }
        result
    }
}
