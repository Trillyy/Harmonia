//! Errori e messaggi di `harmonia-git`.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    err_no_remote => "nessun remote configurato", "no remote configured";
    err_cancelled => "operazione annullata", "operation cancelled";
    err_bare_repo => "operazione non disponibile in un repository bare", "not available in a bare repository";
    err_config_needs_repo => "la configurazione del repository richiede un repository aperto", "repository configuration needs an open repository";
    err_bisect_terminal => "bisect: continua da terminale", "bisect: continue from the terminal";
    err_rebase_empty_message => "il messaggio di un commit non può essere vuoto", "a commit message cannot be empty";
    err_rebase_squash_first => "il primo commit non può essere unito a uno precedente", "the first commit cannot be merged into a previous one";
    err_rebase_not_ancestor => "il commit scelto non è nella storia del branch corrente", "the chosen commit is not in the current branch history";
    err_rebase_has_merges => "tra i commit c'è un merge: il rebase interattivo non lo gestisce", "the commits include a merge: the interactive rebase does not handle it";
    err_rebase_too_many => "troppi commit per un rebase interattivo da qui", "too many commits for an interactive rebase from here";
    err_merge_cannot_skip => "un merge non si può saltare: continua o annulla", "a merge cannot be skipped: continue or abort";
    err_invalid_destination => "destinazione non valida", "invalid destination";
}

impl Tr {
    pub fn err_invalid_target(self, target: &str) -> String {
        choose!(
            self,
            format!("remote o branch non valido: {target}"),
            format!("invalid remote or branch: {target}"),
        )
    }

    pub fn err_not_a_repository(self, path: impl Display) -> String {
        choose!(
            self,
            format!("nessun repository Git in {path}"),
            format!("no Git repository in {path}"),
        )
    }

    pub fn err_open(self, e: impl Display) -> String {
        choose!(
            self,
            format!("apertura del repository: {e}"),
            format!("opening the repository: {e}"),
        )
    }

    pub fn err_refs(self, e: impl Display) -> String {
        choose!(
            self,
            format!("lettura dei riferimenti: {e}"),
            format!("reading references: {e}"),
        )
    }

    pub fn err_status(self, e: impl Display) -> String {
        choose!(
            self,
            format!("stato della working copy: {e}"),
            format!("working copy status: {e}"),
        )
    }

    pub fn err_walk(self, e: impl Display) -> String {
        choose!(
            self,
            format!("visita della history: {e}"),
            format!("walking the history: {e}"),
        )
    }

    pub fn err_git_not_found(self, e: impl Display) -> String {
        choose!(
            self,
            format!("CLI `git` non trovata: installala e assicurati che sia nel PATH ({e})"),
            format!("`git` CLI not found: install it and make sure it is on the PATH ({e})"),
        )
    }

    pub fn err_auth(self, detail: impl Display) -> String {
        choose!(
            self,
            format!(
                "autenticazione non riuscita: configura un credential manager (HTTPS) o una chiave SSH caricata \
                 nell'agent, poi riprova\n\n{detail}"
            ),
            format!(
                "authentication failed: set up a credential manager (HTTPS) or an SSH key loaded in the agent, \
                 then try again\n\n{detail}"
            ),
        )
    }

    pub fn err_timeout(self, seconds: u64) -> String {
        choose!(
            self,
            format!("tempo scaduto dopo {seconds} s"),
            format!("timed out after {seconds} s"),
        )
    }

    pub fn err_git_exit(self, command: &str, status: impl Display) -> String {
        choose!(
            self,
            format!("git {command} terminato con {status}"),
            format!("git {command} exited with {status}"),
        )
    }

    pub fn err_unknown_revision(self, spec: &str, detail: &str) -> String {
        choose!(
            self,
            format!("«{spec}» non è un branch, un tag o un commit di questo repository ({detail})"),
            format!("“{spec}” is not a branch, tag or commit of this repository ({detail})"),
        )
    }

    pub fn err_head_without_branch(self) -> &'static str {
        choose!(
            self,
            "HEAD senza branch né commit",
            "HEAD with neither branch nor commit",
        )
    }
}
