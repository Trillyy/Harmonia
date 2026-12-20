//! Esiti delle operazioni per repo (`harmonia-workspace`): appaiono nei report delle operazioni di massa.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    err_no_home_dir => "impossibile determinare la cartella dell'utente", "cannot determine the user's home folder";
    terminal_not_found => "nessun terminale trovato: indicane uno in Impostazioni → Comandi", "no terminal found: set one in Settings → Commands";
    out_cancelled => "annullato", "cancelled";
    tools_name_empty => "il nome è vuoto", "the name is empty";
    tools_var_name_invalid => "il nome di una variabile non può contenere spazi né «=»", "a variable name cannot contain spaces or \"=\"";
    tools_command_duplicate => "c'è già un comando con questo nome", "a command with this name already exists";
    out_missing_folder => "cartella mancante", "folder missing";
    out_missing_to_clone => "da clonare (cartella mancante)", "to clone (folder missing)";
    out_no_remote => "nessun remote configurato", "no remote configured";
    out_branch_exists => "il branch esiste già", "branch already exists";
    out_no_commits_repo => "repository senza commit", "repository without commits";
    out_created => "creato", "created";
    out_created_active => "creato e attivo", "created and checked out";
    out_already_active => "già attivo", "already checked out";
    out_operation_or_conflicts => "operazione in corso o conflitti", "operation in progress or conflicts";
    out_local_changes => "modifiche locali", "local changes";
    out_checkout => "checkout", "checked out";
    out_created_from_remote => "creato dal branch remoto", "created from the remote branch";
    out_branch_missing => "branch assente", "branch missing";
    out_created_from_head => "creato da HEAD", "created from HEAD";
    out_current_branch => "è il branch corrente", "it is the current branch";
    out_deleted => "eliminato", "deleted";
    out_detached_head => "HEAD staccato", "detached HEAD";
    out_no_upstream => "nessun upstream", "no upstream";
    out_updated => "aggiornato", "updated";
    out_no_commit => "nessun commit", "no commits";
    out_published => "pubblicato", "pushed";
    out_conflicts_to_resolve => "conflitti da risolvere", "conflicts to resolve";
    out_nothing_staged => "niente in stage", "nothing staged";
    out_already_up_to_date => "già aggiornato", "already up to date";
    out_merge_conflicts_kept => "conflitti: merge in corso, da risolvere nel repo", "conflicts: merge in progress, resolve it in the repo";
    out_merge_conflicts_aborted => "conflitti: merge annullato, repo invariato", "conflicts: merge aborted, repo unchanged";
    out_nothing_to_stage => "nessuna modifica da mettere in stage", "no changes to stage";
    out_tag_exists => "tag già presente", "tag already exists";
    out_tag_missing => "tag assente", "tag missing";
    out_deleted_no_remote => "eliminato (nessun remote: solo in locale)", "deleted (no remote: local only)";
    out_remote_exists => "remote già presente", "remote already exists";
    out_created_no_remote => "creato (nessun remote: non pubblicato)", "created (no remote: not pushed)";
    out_no_url => "nessun URL", "no URL";
    out_folder_exists => "cartella già presente", "folder already exists";
    out_cloned => "clonato", "cloned";
    out_identity_same => "identità già impostata", "identity already set";
    out_output_truncated => "[…output troncato, ultime righe]", "[…output truncated, last lines]";
    out_killed_by_signal => "[terminato da un segnale]", "[killed by a signal]";
    out_nothing_new => "nessuna novità", "nothing new";
}

impl Tr {
    pub fn out_identity_set(self, identity: &str) -> String {
        choose!(self, format!("impostata: {identity}"), format!("set: {identity}"))
    }

    pub fn out_identity_replaced(self, before: &str) -> String {
        choose!(
            self,
            format!("impostata (prima: {before})"),
            format!("set (was: {before})")
        )
    }

    pub fn out_cloned_identity(self, identity: &str) -> String {
        choose!(
            self,
            format!("clonato · identità {identity}"),
            format!("cloned · identity {identity}")
        )
    }

    pub fn out_cloned_identity_failed(self, e: impl std::fmt::Display) -> String {
        choose!(
            self,
            format!("clonato · identità non impostata: {e}"),
            format!("cloned · identity not set: {e}")
        )
    }

    pub fn out_remote_added(self, url: &str) -> String {
        choose!(self, format!("aggiunto: {url}"), format!("added: {url}"))
    }

    pub fn out_remote_added_fetched(self, url: &str) -> String {
        choose!(
            self,
            format!("aggiunto e scaricato: {url}"),
            format!("added and fetched: {url}")
        )
    }

    pub fn out_remote_fetch_failed(self, url: &str, e: impl std::fmt::Display) -> String {
        choose!(
            self,
            format!("aggiunto ({url}), ma il fetch non è riuscito: {e}"),
            format!("added ({url}), but the fetch failed: {e}")
        )
    }

    pub fn out_remote_missing(self, remote: &str) -> String {
        choose!(
            self,
            format!("remote {remote} assente"),
            format!("remote {remote} missing"),
        )
    }

    pub fn out_updated_from(self, source: &str) -> String {
        choose!(
            self,
            format!("aggiornato da {source}"),
            format!("updated from {source}"),
        )
    }

    pub fn out_branches_published(self, names: &str) -> String {
        choose!(self, format!("pubblicati: {names}"), format!("pushed: {names}"))
    }

    pub fn out_branches_updated(self, names: &str) -> String {
        choose!(self, format!("aggiornati: {names}"), format!("updated: {names}"))
    }

    pub fn out_published_as(self, remote: &str, branch: &str) -> String {
        choose!(
            self,
            format!("pubblicato come {remote}/{branch}"),
            format!("pushed as {remote}/{branch}")
        )
    }

    pub fn out_merged_into(self, source: &str, branch: &str) -> String {
        choose!(
            self,
            format!("{source} unito in {branch}"),
            format!("{source} merged into {branch}")
        )
    }

    pub fn out_merge_abort_failed(self, error: &str) -> String {
        choose!(
            self,
            format!("conflitti, e l'annullamento del merge non è riuscito: {error}"),
            format!("conflicts, and aborting the merge failed: {error}")
        )
    }

    pub fn out_staged_files(self, n: usize) -> String {
        choose!(
            self,
            format!("{n} file messi in stage"),
            format!("staged {}", self.count(n, "file", "files"))
        )
    }

    pub fn out_committed_files(self, n: usize) -> String {
        choose!(
            self,
            format!("commit di {n} file"),
            format!("committed {}", self.count(n, "file", "files"))
        )
    }

    pub fn out_tag_pushed(self, remote: &str) -> String {
        choose!(
            self,
            format!("creato e pubblicato su {remote}"),
            format!("created and pushed to {remote}")
        )
    }

    pub fn out_tag_push_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("creato in locale, push non riuscito: {e}"),
            format!("created locally, push failed: {e}")
        )
    }

    pub fn out_tag_deleted_remote(self, remote: &str) -> String {
        choose!(
            self,
            format!("eliminato, anche su {remote}"),
            format!("deleted, also on {remote}")
        )
    }

    pub fn out_tag_remote_delete_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("eliminato in locale, eliminazione sul remote non riuscita: {e}"),
            format!("deleted locally, remote deletion failed: {e}")
        )
    }

    /// `status`: com'è uscito il processo («exit code: 1»).
    pub fn terminal_failed(self, status: impl Display) -> String {
        choose!(
            self,
            format!(
                "il terminale non si è aperto ({status}). Controlla il comando in Impostazioni → Comandi"
            ),
            format!("the terminal did not open ({status}). Check the command in Settings → Commands")
        )
    }

    pub fn out_exit_code(self, code: i32) -> String {
        choose!(
            self,
            format!("[codice di uscita {code}]"),
            format!("[exit code {code}]")
        )
    }

    pub fn out_timeout(self, seconds: u64) -> String {
        self.err_timeout(seconds)
    }

    pub fn out_shell_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("impossibile avviare la shell: {e}"),
            format!("could not start the shell: {e}")
        )
    }

    /// Esito di un fetch: `branch remoti: 2 nuovi, 1 aggiornato`.
    pub fn out_fetch_summary(self, new: u32, updated: u32, deleted: u32) -> String {
        let mut parts = Vec::new();
        if new > 0 {
            parts.push(choose!(self, format!("{new} nuovi"), format!("{new} new")));
        }
        if updated > 0 {
            parts.push(choose!(
                self,
                format!("{updated} aggiornati"),
                format!("{updated} updated")
            ));
        }
        if deleted > 0 {
            parts.push(choose!(
                self,
                format!("{deleted} eliminati"),
                format!("{deleted} deleted")
            ));
        }
        choose!(
            self,
            format!("branch remoti: {}", parts.join(", ")),
            format!("remote branches: {}", parts.join(", "))
        )
    }

    pub fn err_manifest_read(self, path: impl Display, e: impl Display) -> String {
        choose!(
            self,
            format!("lettura di {path}: {e}"),
            format!("reading {path}: {e}")
        )
    }

    pub fn err_manifest_invalid(self, e: impl Display) -> String {
        choose!(
            self,
            format!("manifest non valido: {e}"),
            format!("invalid manifest: {e}")
        )
    }

    pub fn err_manifest_repo_location(self, name: impl Display) -> String {
        choose!(
            self,
            format!("repo `{name}`: serve almeno uno tra `path` e `url`"),
            format!("repo `{name}`: at least one of `path` and `url` is required")
        )
    }

    pub fn err_store_io(self, path: impl Display, e: impl Display) -> String {
        choose!(self, format!("I/O su {path}: {e}"), format!("I/O on {path}: {e}"))
    }

    pub fn err_serialize(self, e: impl Display) -> String {
        choose!(
            self,
            format!("serializzazione dei dati: {e}"),
            format!("serializing data: {e}")
        )
    }
}
