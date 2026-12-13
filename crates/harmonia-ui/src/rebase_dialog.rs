//! Finestra del rebase interattivo: un'azione per commit (pick, reword, squash, fixup, drop) e riordino.
//!
//! I commit sono mostrati dal più recente, come nella history; i passi per git vanno dal più vecchio. Squash e fixup
//! uniscono un commit a quello applicato prima (sotto, nella lista). Il messaggio di un gruppo con squash è proposto
//! unendo i messaggi e si può modificare.

use std::sync::Arc;

use egui::RichText;
use harmonia_core::Oid;
use harmonia_core::repo::{RebaseAction, RebaseCommit, RebaseStep, RepoHandle};
use harmonia_git::GitBackend;
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::task::Task;
use crate::text_menu::TextMenuExt;

/// Oltre questo numero di commit il rebase interattivo da UI non è pratico.
const LIMIT: usize = 300;
const LIST_HEIGHT: f32 = 420.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pick,
    Reword,
    Squash,
    Fixup,
    Drop,
}

impl Kind {
    const ALL: [Self; 5] = [Self::Pick, Self::Reword, Self::Squash, Self::Fixup, Self::Drop];

    fn label(self) -> &'static str {
        match self {
            Self::Pick => "Pick",
            Self::Reword => "Reword",
            Self::Squash => "Squash",
            Self::Fixup => "Fixup",
            Self::Drop => "Drop",
        }
    }

    fn help(self) -> &'static str {
        let t = tr();
        match self {
            Self::Pick => t.rebase_pick_help(),
            Self::Reword => t.rebase_reword_help(),
            Self::Squash => t.rebase_squash_help(),
            Self::Fixup => t.rebase_fixup_help(),
            Self::Drop => t.rebase_drop_help(),
        }
    }

    fn joins(self) -> bool {
        matches!(self, Self::Squash | Self::Fixup)
    }
}

#[derive(Debug)]
struct Row {
    commit: RebaseCommit,
    kind: Kind,
    /// Messaggio nuovo (reword, o gruppo con squash che parte da qui).
    message: String,
    /// L'utente ha scritto il messaggio: non lo si ricalcola più.
    edited: bool,
    /// Commit il cui messaggio è già stato unito a `message` (squash che finiscono in questa riga).
    joined: Vec<(Oid, String)>,
}

impl Row {
    /// Allinea il messaggio al gruppo. Uno scritto dall'utente resta: si aggiungono in fondo i messaggi dei commit
    /// appena uniti e si tolgono quelli dei commit non più uniti, se ci sono ancora tali e quali.
    fn sync_message(&mut self, role: &Role) {
        if self.edited {
            for (id, text) in &self.joined {
                if !role.joined.iter().any(|(i, _)| i == id) {
                    let part = format!("\n\n{text}");
                    if let Some(at) = self.message.rfind(&part) {
                        self.message.replace_range(at..at + part.len(), "");
                    }
                }
            }
            for (id, text) in &role.joined {
                if !self.joined.iter().any(|(i, _)| i == id) {
                    self.message.push_str("\n\n");
                    self.message.push_str(text);
                }
            }
        } else if let Some(text) = &role.default_message {
            self.message.clone_from(text);
        }
        if self.joined != role.joined {
            self.joined.clone_from(&role.joined);
        }
    }
}

/// Ruolo di una riga, ricalcolato a ogni frame (poche righe).
#[derive(Debug, Clone, Default)]
struct Role {
    /// Può unirsi a un commit precedente (ce n'è uno applicato prima).
    can_join: bool,
    /// Messaggio proposto se la riga mostra il campo del messaggio.
    default_message: Option<String>,
    /// Commit uniti a questa riga con squash, con il loro messaggio.
    joined: Vec<(Oid, String)>,
}

pub enum Response {
    None,
    Close,
    Start(Oid, Vec<RebaseStep>),
}

type Loaded = Result<Vec<RebaseCommit>, String>;

#[derive(Debug)]
pub struct RebaseDialog {
    base: Oid,
    unpublished: Option<u32>,
    task: Option<Task<Loaded>>,
    rows: Option<Result<Vec<Row>, String>>,
    original: Vec<Oid>,
}

impl RebaseDialog {
    pub fn new(
        base: Oid,
        unpublished: Option<u32>,
        backend: &Arc<dyn GitBackend>,
        handle: &RepoHandle,
        ctx: &egui::Context,
    ) -> Self {
        let (backend, handle) = (Arc::clone(backend), handle.clone());
        let task = Task::spawn("rebase-commits", ctx, move || {
            let commits = backend
                .rebase_commits(&handle, &base, LIMIT)
                .map_err(|e| e.to_string())?;
            if commits.iter().any(|c| c.is_merge) {
                return Err(tr().err_rebase_has_merges().to_owned());
            }
            Ok(commits)
        });
        Self {
            base,
            unpublished,
            task: Some(task),
            rows: None,
            original: Vec::new(),
        }
    }

    fn poll(&mut self) {
        let Some(loaded) = self.task.as_ref().and_then(Task::take) else {
            return;
        };
        self.task = None;
        self.rows = Some(loaded.map(|commits| {
            self.original = commits.iter().map(|c| c.summary.id).collect();
            commits
                .into_iter()
                .map(|commit| Row {
                    message: commit.message.trim_end().to_owned(),
                    commit,
                    kind: Kind::Pick,
                    edited: false,
                    joined: Vec::new(),
                })
                .collect()
        }));
    }

    /// L'utente ha cambiato qualcosa (ordine, azioni, messaggi).
    fn dirty(&self) -> bool {
        let Some(Ok(rows)) = &self.rows else { return false };
        rows.iter()
            .zip(&self.original)
            .any(|(r, id)| r.commit.summary.id != *id || r.kind != Kind::Pick || r.edited)
    }

    /// Ruoli in ordine di visualizzazione (dal più recente). Si scorre in ordine di applicazione (dal più vecchio).
    fn roles(rows: &[Row]) -> Vec<Role> {
        let mut roles = vec![Role::default(); rows.len()];
        let mut applied_before = false;
        let mut opener: Option<usize> = None;
        let mut squashed: Vec<usize> = Vec::new();
        let close = |roles: &mut Vec<Role>, opener: Option<usize>, squashed: &mut Vec<usize>| {
            let Some(o) = opener else { return };
            if !squashed.is_empty() {
                let mut text = rows[o].commit.message.trim_end().to_owned();
                for &s in squashed.iter() {
                    let message = rows[s].commit.message.trim_end();
                    text.push_str("\n\n");
                    text.push_str(message);
                    roles[o]
                        .joined
                        .push((rows[s].commit.summary.id, message.to_owned()));
                }
                roles[o].default_message = Some(text);
            } else if rows[o].kind == Kind::Reword {
                roles[o].default_message = Some(rows[o].commit.message.trim_end().to_owned());
            }
            squashed.clear();
        };
        for i in (0..rows.len()).rev() {
            roles[i].can_join = applied_before;
            match rows[i].kind {
                Kind::Drop => {}
                Kind::Pick | Kind::Reword => {
                    close(&mut roles, opener, &mut squashed);
                    opener = Some(i);
                    applied_before = true;
                }
                Kind::Squash if applied_before => squashed.push(i),
                Kind::Squash | Kind::Fixup => {}
            }
        }
        close(&mut roles, opener, &mut squashed);
        roles
    }
}

/// Passi per git, dal più vecchio; `None` se mancano dei messaggi o se non cambia niente.
fn steps(original: &[Oid], rows: &[Row], roles: &[Role]) -> Option<Vec<RebaseStep>> {
    let order: Vec<Oid> = rows.iter().map(|r| r.commit.summary.id).collect();
    let unchanged = order == original && rows.iter().all(|r| r.kind == Kind::Pick);
    if unchanged {
        return None;
    }
    let mut steps = Vec::with_capacity(rows.len());
    for (row, role) in rows.iter().zip(roles).rev() {
        let action = match row.kind {
            Kind::Pick | Kind::Reword => match &role.default_message {
                Some(_) if row.message.trim().is_empty() => return None,
                Some(_) => RebaseAction::Reword(row.message.clone()),
                None => RebaseAction::Pick,
            },
            Kind::Squash => RebaseAction::Squash,
            Kind::Fixup => RebaseAction::Fixup,
            Kind::Drop => RebaseAction::Drop,
        };
        if row.kind.joins() && !role.can_join {
            return None;
        }
        steps.push(RebaseStep {
            id: row.commit.summary.id,
            action,
        });
    }
    Some(steps)
}

impl RebaseDialog {
    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme, busy: bool) -> Response {
        self.poll();
        let mut response = Response::None;
        let muted = theme.ui.text_muted;
        let base = self.base;
        let unpublished = self.unpublished;
        let original = self.original.clone();
        let mut start = None;
        let modal = egui::Modal::new(egui::Id::unique("rebase-dialog")).show(ctx, |ui| {
            ui.set_width(640.0);
            ui.heading(tr().rebase_i_title(&base.short(8)));
            let rows = match &mut self.rows {
                None => {
                    ui.label(RichText::new(tr().rebase_i_loading()).color(muted));
                    None
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e.as_str()).color(theme.ui.error));
                    None
                }
                Some(Ok(rows)) => Some(rows),
            };
            if let Some(rows) = rows {
                ui.label(RichText::new(tr().rebase_i_intro()).small().color(muted));
                ui.add_space(4.0);
                let roles = Self::roles(rows);
                for (row, role) in rows.iter_mut().zip(&roles) {
                    row.sync_message(role);
                }
                let mut swap: Option<usize> = None;
                let count = rows.len();
                egui::ScrollArea::vertical()
                    .max_height(crate::layout::modal_list_height(ui, LIST_HEIGHT, 80.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (i, (row, role)) in rows.iter_mut().zip(&roles).enumerate() {
                            row_ui(ui, theme, i, count, row, role, &mut swap);
                        }
                    });
                if let Some(i) = swap {
                    rows.swap(i - 1, i);
                }
                if let Some(u) = unpublished
                    && rows.len() > u as usize
                {
                    ui.label(
                        RichText::new(tr().rebase_i_published(rows.len() - u as usize))
                            .color(theme.ui.warning),
                    );
                }
                start = steps(&original, rows, &roles);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy && start.is_some(), egui::Button::new(tr().rebase_i_run()))
                    .on_disabled_hover_text(if busy {
                        tr().wc_busy()
                    } else {
                        tr().rebase_i_not_ready()
                    })
                    .clicked()
                    && let Some(steps) = start.take()
                {
                    response = Response::Start(base, steps);
                }
                if ui.button(tr().cancel()).clicked() {
                    response = Response::Close;
                }
            });
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
        if modal.should_close() && matches!(response, Response::None) && !self.dirty() {
            response = Response::Close;
        }
        response
    }
}

fn row_ui(
    ui: &mut egui::Ui,
    theme: &Theme,
    i: usize,
    count: usize,
    row: &mut Row,
    role: &Role,
    swap: &mut Option<usize>,
) {
    let muted = theme.ui.text_muted;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(i > 0, egui::Button::new(crate::icons::Icon::Ahead.rich()).small())
            .on_hover_text(tr().rebase_i_move_up())
            .clicked()
        {
            *swap = Some(i);
        }
        if ui
            .add_enabled(
                i + 1 < count,
                egui::Button::new(crate::icons::Icon::Behind.rich()).small(),
            )
            .on_hover_text(tr().rebase_i_move_down())
            .clicked()
        {
            *swap = Some(i + 1);
        }
        egui::ComboBox::from_id_salt(("rebase-kind", row.commit.summary.id))
            .width(90.0)
            .selected_text(row.kind.label())
            .show_ui(ui, |ui| {
                for kind in Kind::ALL {
                    let enabled = !kind.joins() || role.can_join;
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.selectable_value(&mut row.kind, kind, kind.label())
                            .on_hover_text(kind.help());
                    });
                }
            });
        if row.kind.joins() {
            ui.label(crate::icons::Icon::Joins.rich().color(muted));
        }
        ui.label(
            RichText::new(row.commit.summary.id.short(8))
                .monospace()
                .color(muted),
        );
        let summary = RichText::new(&row.commit.summary.summary);
        let summary = match row.kind {
            Kind::Drop => summary.strikethrough().color(muted),
            Kind::Fixup => summary.color(muted),
            _ => summary.color(theme.ui.text),
        };
        ui.add(egui::Label::new(summary).truncate());
    });
    if row.kind.joins() && !role.can_join {
        ui.label(
            RichText::new(tr().err_rebase_squash_first())
                .small()
                .color(theme.ui.warning),
        );
    }
    if role.default_message.is_some() && !row.kind.joins() && row.kind != Kind::Drop {
        ui.indent(("rebase-message", row.commit.summary.id), |ui| {
            let edit = ui
                .add(
                    egui::TextEdit::multiline(&mut row.message)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .text_menu();
            if edit.changed() {
                row.edited = true;
            }
            if row.message.trim().is_empty() {
                ui.label(
                    RichText::new(tr().err_rebase_empty_message())
                        .small()
                        .color(theme.ui.warning),
                );
            }
        });
    }
}
