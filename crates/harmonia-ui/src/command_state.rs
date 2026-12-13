//! Quali comandi si possono eseguire adesso: le stesse condizioni per toolbar, barra dei menu e palette.

use crate::bulk_view::BulkRun;
use crate::repo_view::RepoView;
use crate::{Center, HarmoniaApp};

#[derive(Debug, Clone, Copy)]
pub(crate) struct CommandState {
    /// La dashboard è in vista.
    pub in_dashboard: bool,
    /// Il repo è in vista, anche se si sta ancora aprendo o non si è aperto.
    pub in_repo: bool,
    /// Il repo è aperto, anche se non è in vista.
    pub repo_open: bool,
    /// Un'operazione di rete o di massa è in corso: se ne avvia una alla volta.
    pub net_busy: bool,
    /// Operazioni di rete, sui repo della dashboard o su quello in vista.
    pub can_fetch: bool,
    /// Operazioni di massa: serve almeno un repo su cui agire.
    pub can_bulk: bool,
    /// Operazioni di rete sul repo in vista.
    pub can_net: bool,
    /// Scritture sul repo in vista: una alla volta.
    pub can_write: bool,
    /// Serve anche qualcosa da mettere da parte.
    pub can_stash: bool,
    /// Serve anche un commit.
    pub can_tag: bool,
    pub can_undo: bool,
}

impl HarmoniaApp {
    pub(crate) fn command_state(&self) -> CommandState {
        let repo = self.repo.as_ref();
        let in_dashboard = self.center == Center::Dashboard && self.dashboard.is_some();
        let in_repo = self.center == Center::Repo && repo.is_some();
        let repo_open = repo.is_some_and(RepoView::is_open);
        let net_busy = self.fetch.as_ref().is_some_and(BulkRun::is_running);
        let can_fetch = !net_busy && self.can_fetch();
        let can_undo = repo_open && !repo.is_some_and(RepoView::is_busy);
        let can_write = in_repo && can_undo;
        CommandState {
            in_dashboard,
            in_repo,
            repo_open,
            net_busy,
            can_fetch,
            can_bulk: in_dashboard && can_fetch,
            can_net: in_repo && can_fetch,
            can_write,
            can_stash: can_write && repo.is_some_and(RepoView::can_stash),
            can_tag: can_write && repo.is_some_and(RepoView::can_tag),
            can_undo,
        }
    }
}
