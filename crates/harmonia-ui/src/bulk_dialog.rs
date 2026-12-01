//! Finestra delle operazioni di massa: parametri, ambito (selezione o tutto il workspace), anteprima per repo e
//! conferma. L'anteprima usa lo stato già letto dalla dashboard (nessuna I/O) e rispecchia le regole delle
//! operazioni in `harmonia_workspace::coordinated`; l'esito reale arriva nel report.

use std::path::Path;
use std::sync::Arc;

use egui::RichText;
use egui_extras::{Column, TableBuilder};
use harmonia_core::repo::{Head, PullMode};
use harmonia_git::GitBackend;
use harmonia_theme::Theme;
use harmonia_workspace::RepoEntry;
use harmonia_workspace::bulk::RepoOp;
use harmonia_workspace::coordinated::{self, MissingBranch};
use harmonia_workspace::ops::RepoSnapshot;

/// Operazioni disponibili.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkKind {
    CreateBranch,
    Checkout,
    DeleteBranch,
    PullAll,
    PushAll,
    Commit,
    Tag,
    Clone,
    Command,
}

impl BulkKind {
    pub const MENU: [BulkKind; 9] = [
        Self::CreateBranch,
        Self::Checkout,
        Self::DeleteBranch,
        Self::PullAll,
        Self::PushAll,
        Self::Commit,
        Self::Tag,
        Self::Clone,
        Self::Command,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::CreateBranch => "Crea branch",
            Self::Checkout => "Checkout branch",
            Self::DeleteBranch => "Elimina branch",
            Self::PullAll => "Pull",
            Self::PushAll => "Push",
            Self::Commit => "Commit coordinato",
            Self::Tag => "Tag coordinato",
            Self::Clone => "Clona i mancanti",
            Self::Command => "Esegui comando",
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
    scope: String,
    name: String,
    message: String,
    checkout: bool,
    missing: MissingBranch,
    skip_dirty: bool,
    force: bool,
    pull_mode: PullMode,
    set_upstream: bool,
    signoff: bool,
    push_tag: bool,
    command: String,
    recent_commands: Vec<String>,
}

/// Operazione pronta da avviare.
pub struct Launch {
    pub label: String,
    pub repos: Vec<RepoEntry>,
    pub exclusive: bool,
    pub op: Arc<RepoOp<String>>,
    /// Comando da ricordare tra i recenti.
    pub command: Option<String>,
}

impl BulkDialog {
    pub fn new(kind: BulkKind, targets: Vec<RepoEntry>, scope: String, recent_commands: Vec<String>) -> Self {
        Self {
            kind,
            targets,
            scope,
            name: String::new(),
            message: String::new(),
            checkout: true,
            missing: MissingBranch::Skip,
            skip_dirty: true,
            force: false,
            pull_mode: PullMode::Merge,
            set_upstream: true,
            signoff: false,
            push_tag: true,
            command: recent_commands.first().cloned().unwrap_or_default(),
            recent_commands,
        }
    }

    pub fn set_name(&mut self, name: &str) {
        self.name = name.to_owned();
    }

    fn valid(&self) -> bool {
        match self.kind {
            BulkKind::CreateBranch | BulkKind::Checkout | BulkKind::DeleteBranch => {
                crate::repo_view::valid_branch_name(&self.name)
            }
            BulkKind::Tag => crate::repo_view::valid_branch_name(&self.name),
            BulkKind::Commit => !self.message.trim().is_empty(),
            BulkKind::Command => !self.command.trim().is_empty(),
            BulkKind::PullAll | BulkKind::PushAll | BulkKind::Clone => true,
        }
    }

    /// Previsione per un repo, con le stesse regole delle operazioni reali.
    fn plan(&self, entry: &RepoEntry, snap: Option<&RepoSnapshot>) -> Plan {
        if self.kind == BulkKind::Clone {
            return match (&entry.url, entry.path.exists()) {
                (None, _) => Plan::Skip("nessun URL".into()),
                (Some(_), true) => Plan::Skip("già presente".into()),
                (Some(url), false) => Plan::Run(format!("clone da {url}")),
            };
        }
        if self.kind == BulkKind::Command {
            return if entry.path.is_dir() {
                Plan::Run(self.command.trim().to_owned())
            } else {
                Plan::Skip("cartella mancante".into())
            };
        }
        let Some(s) = snap else {
            return if entry.path.exists() {
                Plan::Unknown
            } else {
                Plan::Skip("cartella mancante".into())
            };
        };
        let st = &s.status;
        let name = self.name.trim();
        let current = st.head.branch_name();
        let busy = st.in_progress.is_some() || st.conflicts() > 0;
        match self.kind {
            BulkKind::CreateBranch => {
                if s.names.has_local(name) {
                    Plan::Skip("esiste già".into())
                } else if matches!(st.head, Head::Unborn { .. }) {
                    Plan::Skip("repository senza commit".into())
                } else {
                    Plan::Run(format!(
                        "da {}{}",
                        s.branch(),
                        if self.checkout { ", poi checkout" } else { "" }
                    ))
                }
            }
            BulkKind::Checkout => {
                if current == Some(name) {
                    Plan::Run("già attivo".into())
                } else if busy {
                    Plan::Skip("operazione in corso o conflitti".into())
                } else if self.skip_dirty && st.is_dirty() {
                    Plan::Skip("modifiche locali".into())
                } else if s.names.has_local(name) {
                    Plan::Run(format!("{} → {name}", s.branch()))
                } else if s.names.has_remote(name) {
                    Plan::Run("creato dal branch remoto".into())
                } else if self.missing == MissingBranch::CreateFromHead {
                    Plan::Run(format!("creato da {}", s.branch()))
                } else {
                    Plan::Skip("branch assente".into())
                }
            }
            BulkKind::DeleteBranch => {
                if current == Some(name) {
                    Plan::Skip("è il branch corrente".into())
                } else if !s.names.has_local(name) {
                    Plan::Skip("branch assente".into())
                } else if self.force {
                    Plan::Run("eliminato anche se non unito".into())
                } else {
                    Plan::Run("eliminato se unito".into())
                }
            }
            BulkKind::PullAll => {
                if matches!(st.head, Head::Detached(_)) {
                    Plan::Skip("HEAD staccato".into())
                } else if st.upstream.is_none() {
                    Plan::Skip("nessun upstream".into())
                } else if busy {
                    Plan::Skip("operazione in corso o conflitti".into())
                } else if self.skip_dirty && st.is_dirty() {
                    Plan::Skip("modifiche locali".into())
                } else {
                    let behind = st
                        .upstream
                        .as_ref()
                        .and_then(|u| u.divergence)
                        .map_or(0, |d| d.behind);
                    Plan::Run(if behind > 0 {
                        format!("{behind} commit da integrare (all'ultimo fetch)")
                    } else {
                        "pull".into()
                    })
                }
            }
            BulkKind::PushAll => match (&st.head, &st.upstream) {
                (Head::Detached(_), _) => Plan::Skip("HEAD staccato".into()),
                (Head::Unborn { .. }, _) => Plan::Skip("nessun commit".into()),
                (_, Some(u)) => {
                    let ahead = u.divergence.map_or(0, |d| d.ahead);
                    Plan::Run(if ahead > 0 {
                        format!("{ahead} commit → {}", u.name)
                    } else {
                        format!("→ {} (niente di nuovo all'ultimo fetch)", u.name)
                    })
                }
                (_, None) if !self.set_upstream => Plan::Skip("nessun upstream".into()),
                (_, None) => match s.names.preferred_remote() {
                    Some(r) => Plan::Run(format!("nuovo: {r}/{}", s.branch())),
                    None => Plan::Skip("nessun remote".into()),
                },
            },
            BulkKind::Commit => {
                let staged = st.files.iter().filter(|f| f.staged.is_some()).count();
                if st.conflicts() > 0 {
                    Plan::Skip("conflitti da risolvere".into())
                } else if staged == 0 {
                    Plan::Skip("niente in stage".into())
                } else {
                    Plan::Run(crate::dashboard_view::plural(
                        staged,
                        "file in stage",
                        "file in stage",
                    ))
                }
            }
            BulkKind::Tag => {
                if s.names.has_tag(name) {
                    Plan::Skip("tag già presente".into())
                } else if matches!(st.head, Head::Unborn { .. }) {
                    Plan::Skip("repository senza commit".into())
                } else {
                    let push = if self.push_tag {
                        s.names.preferred_remote().map(|r| format!(", push su {r}"))
                    } else {
                        None
                    };
                    Plan::Run(format!("su {}{}", s.branch(), push.unwrap_or_default()))
                }
            }
            BulkKind::Clone | BulkKind::Command => Plan::Unknown,
        }
    }

    fn params(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let warn = |ui: &mut egui::Ui, text: &str| {
            ui.label(RichText::new(text).color(theme.ui.warning));
        };
        match self.kind {
            BulkKind::CreateBranch => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("feature/JIRA-123")
                        .desired_width(400.0),
                );
                ui.checkbox(&mut self.checkout, "Passa al nuovo branch");
                ui.label(RichText::new("Il branch parte dal commit corrente di ogni repo.").small());
            }
            BulkKind::Checkout => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("feature/JIRA-123")
                        .desired_width(400.0),
                );
                ui.label("Dove il branch non esiste (né locale né remoto):");
                ui.radio_value(&mut self.missing, MissingBranch::Skip, "salta il repo");
                ui.radio_value(
                    &mut self.missing,
                    MissingBranch::CreateFromHead,
                    "crealo dal commit corrente",
                );
                ui.checkbox(&mut self.skip_dirty, "Salta i repo con modifiche locali");
            }
            BulkKind::DeleteBranch => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("feature/JIRA-123")
                        .desired_width(400.0),
                );
                ui.label(RichText::new("Solo i branch locali; quelli remoti non vengono toccati. Il branch corrente non si elimina mai.").small());
                ui.checkbox(&mut self.force, "Elimina anche se non unito (-D)");
                if self.force {
                    warn(
                        ui,
                        "I commit presenti solo su questi branch non saranno più raggiungibili (recuperabili per un po' dal reflog).",
                    );
                }
            }
            BulkKind::PullAll => {
                ui.radio_value(&mut self.pull_mode, PullMode::Merge, "Merge");
                ui.radio_value(&mut self.pull_mode, PullMode::Rebase, "Rebase");
                ui.radio_value(
                    &mut self.pull_mode,
                    PullMode::FastForwardOnly,
                    "Solo fast-forward",
                );
                ui.checkbox(&mut self.skip_dirty, "Salta i repo con modifiche locali");
            }
            BulkKind::PushAll => {
                ui.checkbox(
                    &mut self.set_upstream,
                    "Pubblica i branch senza upstream sul remote (origin o il primo)",
                );
                ui.label(
                    RichText::new(
                        "Il push di massa non è mai forzato: per quello usa il Push del singolo repo.",
                    )
                    .small(),
                );
            }
            BulkKind::Commit => {
                ui.add(
                    egui::TextEdit::multiline(&mut self.message)
                        .hint_text("Messaggio (stesso per tutti i repo)")
                        .desired_rows(3)
                        .desired_width(400.0),
                );
                ui.checkbox(&mut self.signoff, "Sign-off");
                ui.label(RichText::new("Ogni repo committa ciò che ha in stage.").small());
            }
            BulkKind::Tag => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("v1.4.0")
                        .desired_width(400.0),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut self.message)
                        .hint_text("Messaggio (facoltativo: con messaggio il tag è annotato)")
                        .desired_rows(2)
                        .desired_width(400.0),
                );
                ui.checkbox(&mut self.push_tag, "Pubblica il tag sul remote");
            }
            BulkKind::Clone => {
                ui.label(
                    RichText::new("Clona i repo del workspace che hanno un URL ma non sono sul disco.")
                        .small(),
                );
            }
            BulkKind::Command => {
                ui.add(
                    egui::TextEdit::singleline(&mut self.command)
                        .hint_text("es. cargo build, mvn -q test, npm ci")
                        .desired_width(400.0)
                        .font(egui::TextStyle::Monospace),
                );
                if !self.recent_commands.is_empty() {
                    egui::ComboBox::from_id_salt("recent-commands")
                        .selected_text("Recenti")
                        .show_ui(ui, |ui| {
                            for c in &self.recent_commands {
                                ui.selectable_value(&mut self.command, c.clone(), c);
                            }
                        });
                }
                warn(
                    ui,
                    "Il comando gira con la shell di sistema nella cartella di ogni repo, con i tuoi permessi.",
                );
            }
        }
    }

    fn launch(&self, backend: Arc<dyn GitBackend>, repos: Vec<RepoEntry>) -> Launch {
        let name = self.name.trim().to_owned();
        let message = self.message.trim().to_owned();
        let (label, op, command) = match self.kind {
            BulkKind::CreateBranch => (
                format!("Crea {name}"),
                coordinated::create_branch_op(backend, name, None, self.checkout),
                None,
            ),
            BulkKind::Checkout => (
                format!("Checkout {name}"),
                coordinated::checkout_op(backend, name, self.missing, self.skip_dirty),
                None,
            ),
            BulkKind::DeleteBranch => (
                format!("Elimina {name}"),
                coordinated::delete_branch_op(backend, name, self.force),
                None,
            ),
            BulkKind::PullAll => (
                "Pull".to_owned(),
                coordinated::pull_all_op(backend, self.pull_mode, self.skip_dirty),
                None,
            ),
            BulkKind::PushAll => (
                "Push".to_owned(),
                coordinated::push_all_op(backend, self.set_upstream),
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
            BulkKind::Clone => ("Clone".to_owned(), coordinated::clone_op(backend), None),
            BulkKind::Command => {
                let cmd = self.command.trim().to_owned();
                (
                    format!("Comando: {cmd}"),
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
        let mut result = None;
        let modal = egui::Modal::new(egui::Id::unique("bulk-dialog")).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.heading(self.kind.title());
            ui.label(RichText::new(&self.scope).color(theme.ui.text_muted));
            ui.add_space(4.0);
            self.params(ui, theme);
            ui.separator();

            // Stato letto a ogni frame: l'anteprima resta valida se un repo cambia con la finestra aperta.
            let plans: Vec<Plan> = self
                .targets
                .iter()
                .map(|e| self.plan(e, snapshot(&e.path)))
                .collect();
            let runs = plans.iter().filter(|p| matches!(p, Plan::Run(_))).count();
            let skips = plans.iter().filter(|p| matches!(p, Plan::Skip(_))).count();
            let unknown = plans.len() - runs - skips;
            let mut summary = format!(
                "Anteprima: {} · {}",
                crate::dashboard_view::plural(runs, "repo eseguito", "repo eseguiti"),
                crate::dashboard_view::plural(skips, "saltato", "saltati")
            );
            if unknown > 0 {
                summary.push_str(&format!(" · {unknown} in lettura"));
            }
            ui.label(RichText::new(summary).strong());
            if unknown > 0 {
                ui.label(
                    RichText::new("Attendi che lo stato di tutti i repo sia letto per poter eseguire.")
                        .color(theme.ui.warning),
                );
            }
            let row_h = ui.spacing().interact_size.y;
            ui.push_id("bulk-preview", |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .max_scroll_height(260.0)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::initial(200.0).clip(true))
                    .column(Column::exact(70.0))
                    .column(Column::remainder().clip(true))
                    .body(|body| {
                        body.rows(row_h, self.targets.len(), |mut row| {
                            let i = row.index();
                            let entry = &self.targets[i];
                            let (tag, color, text) = match &plans[i] {
                                Plan::Run(t) => ("ESEGUE", theme.status.ok, t.clone()),
                                Plan::Skip(t) => ("SALTA", theme.ui.warning, t.clone()),
                                Plan::Unknown => ("?", theme.ui.text_muted, "stato non ancora letto".into()),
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
                let go = format!(
                    "Esegui su {}",
                    crate::dashboard_view::plural(runs, "repo", "repo")
                );
                if ui
                    .add_enabled(self.valid() && runs > 0 && unknown == 0, egui::Button::new(go))
                    .clicked()
                {
                    // Tutti i repo, anche quelli che l'anteprima salta: il report li elenca con il motivo e
                    // l'operazione ricontrolla comunque lo stato reale (che può essere cambiato nel frattempo).
                    let repos = self.targets.clone();
                    result = Some(Some(self.launch(Arc::clone(backend), repos)));
                }
                if ui.button("Annulla").clicked() {
                    result = Some(None);
                }
            });
        });
        if modal.should_close() && result.is_none() {
            result = Some(None);
        }
        result
    }
}
