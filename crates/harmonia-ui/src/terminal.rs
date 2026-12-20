//! Apertura di un terminale esterno nella cartella di un repository o di un workspace, con le loro variabili.

use std::path::PathBuf;

use harmonia_i18n::tr;
use harmonia_workspace::{Workspace, WorkspaceId, terminal};

use crate::task::Task;
use crate::{Center, HarmoniaApp};

/// Dove aprire il terminale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalTarget {
    Repo(PathBuf),
    Workspace(WorkspaceId),
}

/// Motivo per cui non si può aprire un terminale nel workspace (per `menu_item`): non ha una cartella.
pub(crate) fn blocked(ws: &Workspace) -> Option<&'static str> {
    ws.terminal_dir().is_none().then(|| tr().terminal_no_folder())
}

impl HarmoniaApp {
    /// Apre un terminale in `target` con le variabili che avrebbe un comando lanciato lì. Un errore diventa un avviso.
    pub(crate) fn open_terminal(&mut self, target: &TerminalTarget, ctx: &egui::Context) {
        let (dir, env) = match target {
            TerminalTarget::Repo(path) => (
                path.clone(),
                self.command_env(self.context_workspace(path), Some(path)),
            ),
            TerminalTarget::Workspace(id) => {
                let Some(ws) = self.workspaces.get(id) else { return };
                let Some(dir) = ws.terminal_dir() else {
                    self.warn(tr().menu_open_terminal(), tr().terminal_no_folder());
                    return;
                };
                (dir, self.command_env(Some(ws), None))
            }
        };
        let custom = self.settings.commands.terminal.clone();
        // Il risultato non serve: l'errore passa da `report_open_failure`, e il `Task` ridisegna alla fine.
        Task::spawn("open-terminal", ctx, move || {
            if let Err(error) = terminal::open(&dir, &env, custom.as_deref()) {
                crate::report_open_failure(&dir, &error);
            }
        });
    }

    /// Apre il terminale per ciò che è in vista: il workspace in dashboard, altrimenti il repository.
    pub(crate) fn open_terminal_here(&mut self, ctx: &egui::Context) {
        let target = match self.center {
            Center::Dashboard => self.active_ws.clone().map(TerminalTarget::Workspace),
            Center::Repo => self
                .repo
                .as_ref()
                .map(|r| TerminalTarget::Repo(r.path().to_path_buf())),
            Center::Welcome => None,
        };
        match target {
            Some(target) => self.open_terminal(&target, ctx),
            None => self.warn(tr().menu_open_terminal(), tr().need_repo()),
        }
    }
}
