//! Vista del repository: schede, barra laterale (branch, remote, tag, stash), dialoghi, operazioni in corso.

use crate::{Tr, choose, strings};

strings! {
    repo_close_file_tab => "Chiudi la scheda del file", "Close the file tab";
    repo_reading_status => "Lettura dello stato…", "Reading the status…";
    repo_clean => "pulito", "clean";
    checkout_refused => "Git ha rifiutato il checkout:", "Git refused the checkout:";
    checkout_stash_hint => "Puoi mettere da parte le modifiche locali (anche i file non tracciati) in uno stash e poi cambiare branch. Lo stash resta nell'elenco STASH, da riapplicare quando vuoi.", "You can put your local changes (untracked files included) in a stash and then switch branch. The stash stays in the STASH list, to apply whenever you want.";
    checkout_stash_and_switch => "Stash e checkout", "Stash and checkout";
    checkout_stash_done => "modifiche nello stash, branch cambiato", "changes stashed, branch switched";
    repo_unavailable => "Repository non disponibile", "Repository not available";
    repo_no_changes => "Nessuna modifica", "No changes";
    repo_new_branch_from_head => "Nuovo branch da HEAD", "New branch from HEAD";
    repo_local => "locali", "local";
    repo_no_upstream => "nessun upstream", "no upstream";
    repo_new_branch_here => "Nuovo branch da qui…", "New branch from here…";
    repo_merge_into_current => "Merge nel branch corrente", "Merge into the current branch";
    repo_rebase_current_onto => "Rebase del corrente su questo…", "Rebase the current branch onto this…";
    repo_rename => "Rinomina…", "Rename…";
    repo_delete => "Elimina…", "Delete…";
    repo_stash_hint => "Metti da parte le modifiche", "Set changes aside";
    stash_show => "Mostra", "Show";
    stash_untitled => "senza descrizione", "no description";
    stash_tooltip => "Clic per vedere il contenuto e applicarlo", "Click to see its contents and apply it";
    undo_run => "Annulla operazione", "Undo operation";
    undo_detached => "Annulla funziona su un branch: HEAD è staccato.", "Undo works on a branch: HEAD is detached.";
    undo_nothing => "Non c'è un'operazione da annullare su questo branch.", "There is no operation to undo on this branch.";
    undo_soft_note => "Le modifiche del commit tornano in stage.", "The commit's changes go back to the stage.";
    undo_keep_note => "I file tornano allo stato precedente. Se dovesse toccare file con modifiche locali, git si ferma senza cambiare niente.", "Files go back to the previous state. If that would touch files with local changes, git stops without changing anything.";
    stash_close => "Chiudi lo stash", "Close the stash";
    stash_apply => "Applica", "Apply";
    stash_pop => "Applica ed elimina", "Apply and delete";
    stash_apply_label => "Applica stash", "Apply stash";
    stash_pop_label => "Applica ed elimina stash", "Apply and delete stash";

    // Dialoghi dei branch
    branch_new => "Nuovo branch", "New branch";
    branch_switch => "Passa al nuovo branch", "Switch to the new branch";
    branch_invalid_name => "Nome non valido per git (spazi, `..`, `~^:?*[\\`…)", "Invalid name for git (spaces, `..`, `~^:?*[\\`…)";
    create => "Crea", "Create";
    rename => "Rinomina", "Rename";
    delete => "Elimina", "Delete";
    branch_delete_note => "Il branch locale viene eliminato; quello remoto non viene toccato.", "The local branch is deleted; the remote one is not touched.";
    branch_force_delete => "Elimina anche se non è unito (-D)", "Delete even if not merged (-D)";

    // Tag
    tag_new_hint => "Nuovo tag su HEAD", "New tag on HEAD";
    tag_show_in_history => "Mostra nella history", "Show in history";
    tag_checkout_hint => "Checkout del tag: HEAD resta staccato sul suo commit", "Tag checkout: HEAD stays detached on its commit";
    tag_copy_name => "Copia nome", "Copy name";
    tag_annotated => "tag annotato", "annotated tag";
    tag_lightweight => "tag leggero", "lightweight tag";
    tag_delete_note => "Il tag locale viene eliminato. Chi ha già scaricato il tag dal remote lo conserva.", "The local tag is deleted. Anyone who already fetched it from the remote keeps it.";
    tag_delete_remote_warning => "Il tag sparirà dal remote: le release o le pipeline che lo usano potrebbero non trovarlo più.", "The tag will disappear from the remote: releases or pipelines using it may no longer find it.";

    // Operazioni in corso
    integration_done => "completato", "completed";
    integration_conflicts => "conflitti da risolvere nella Working copy", "conflicts to resolve in the Working copy";
    op_open_working_copy => "Apri working copy", "Open working copy";
    op_conflicts_resolved => "conflitti risolti: puoi continuare", "conflicts resolved: you can continue";
    op_continue => "Continua", "Continue";
    op_skip => "Salta", "Skip";
    op_skip_hint => "Salta il commit corrente e prosegue con i successivi", "Skip the current commit and go on with the next ones";
    op_abort_menu => "Annulla operazione…", "Abort operation…";
    op_abort => "Annulla operazione", "Abort operation";
    confirm => "Conferma", "Confirm";
    back => "Indietro", "Back";
    rebase_warning => "Il rebase riscrive i commit: se il branch è già pubblicato, servirà un push forzato e chi lo usa dovrà riallinearsi.", "Rebase rewrites commits: if the branch is already pushed, a force push will be needed and anyone using it will have to realign.";
    stash_drop_warning => "Le modifiche salvate nello stash andranno perse.", "The changes saved in the stash will be lost.";

    // Finestra Stash
    stash_intro => "Mette da parte le modifiche e riporta i file all'ultimo commit.", "Sets changes aside and restores files to the last commit.";
    stash_description_hint => "Descrizione (facoltativa)", "Description (optional)";
    stash_include_untracked => "Includi i file non tracciati", "Include untracked files";
    stash_files => "File da mettere da parte:", "Files to set aside:";
}

impl Tr {
    pub fn repo_opening(self, path: impl std::fmt::Display) -> String {
        choose!(self, format!("Apertura di {path}…"), format!("Opening {path}…"))
    }

    pub fn repo_detached_at(self, short: &str) -> String {
        choose!(
            self,
            format!("HEAD staccato su {short}"),
            format!("HEAD detached at {short}")
        )
    }

    pub fn repo_in_progress(self, op: &str) -> String {
        choose!(self, format!("{op} in corso"), format!("{op} in progress"))
    }

    pub fn repo_upstream(self, name: &str) -> String {
        format!("upstream: {name}")
    }

    pub fn repo_checkout_of(self, name: &str) -> String {
        choose!(self, format!("Checkout di {name}"), format!("Checkout {name}"))
    }

    pub fn checkout_failed_title(self, name: &str) -> String {
        choose!(
            self,
            format!("Impossibile passare a {name}"),
            format!("Cannot switch to {name}")
        )
    }

    pub fn checkout_stash_message(self, name: &str) -> String {
        choose!(
            self,
            format!("Prima del checkout di {name}"),
            format!("Before checking out {name}")
        )
    }

    pub fn checkout_failed_after_stash(self, error: &str) -> String {
        choose!(
            self,
            format!("modifiche nello stash, ma il checkout non è riuscito: {error}"),
            format!("changes stashed, but the checkout failed: {error}")
        )
    }

    pub fn stash_on_branch(self, branch: &str) -> String {
        choose!(self, format!("su {branch}"), format!("on {branch}"))
    }

    pub fn branch_from(self, start: &str) -> String {
        choose!(self, format!("Da: {start}"), format!("From: {start}"))
    }

    pub fn branch_rename_title(self, old: &str) -> String {
        choose!(self, format!("Rinomina {old}"), format!("Rename {old}"))
    }

    pub fn branch_delete_title(self, name: &str) -> String {
        choose!(self, format!("Elimina {name}"), format!("Delete {name}"))
    }

    pub fn tag_delete_title(self, name: &str) -> String {
        choose!(
            self,
            format!("Elimina il tag {name}"),
            format!("Delete tag {name}")
        )
    }

    pub fn tag_delete_on_remote(self, remote: &str) -> String {
        choose!(
            self,
            format!("Elimina anche su {remote}"),
            format!("Also delete on {remote}")
        )
    }

    pub fn tag_push_to(self, remote: &str) -> String {
        choose!(self, format!("Pubblica su {remote}"), format!("Push to {remote}"))
    }

    pub fn tag_push_label(self, name: &str) -> String {
        choose!(self, format!("Push del tag {name}"), format!("Push tag {name}"))
    }

    pub fn branch_new_label(self, name: &str) -> String {
        choose!(self, format!("Nuovo branch {name}"), format!("New branch {name}"))
    }

    pub fn merge_of(self, target: &str) -> String {
        choose!(self, format!("Merge di {target}"), format!("Merge {target}"))
    }

    pub fn rebase_onto(self, target: &str) -> String {
        choose!(
            self,
            format!("Rebase su {target}"),
            format!("Rebase onto {target}")
        )
    }

    pub fn n_conflicts_to_resolve(self, n: usize) -> String {
        choose!(
            self,
            self.count(n, "conflitto da risolvere", "conflitti da risolvere"),
            self.count(n, "conflict to resolve", "conflicts to resolve")
        )
    }

    pub fn abort_confirm(self, op: &str) -> String {
        choose!(
            self,
            format!(
                "Annullare il {op} in corso? Il repository torna allo stato precedente e le risoluzioni dei conflitti \
                 fatte finora vanno perse."
            ),
            format!(
                "Abort the {op} in progress? The repository goes back to its previous state and the conflict \
                 resolutions made so far are lost."
            )
        )
    }

    pub fn rebase_confirm(self, target: &str) -> String {
        choose!(
            self,
            format!("Riapplicare i commit del branch corrente sopra {target}?"),
            format!("Replay the current branch's commits on top of {target}?")
        )
    }

    pub fn stash_drop_confirm(self, name: &str) -> String {
        choose!(
            self,
            format!("Eliminare lo stash «{name}»?"),
            format!("Delete the stash «{name}»?")
        )
    }

    pub fn stash_drop_label(self, name: &str) -> String {
        choose!(
            self,
            format!("Elimina stash «{name}»"),
            format!("Delete stash «{name}»")
        )
    }
}

impl Tr {
    pub fn blocked_in_progress(self, op: &str) -> String {
        choose!(
            self,
            format!("C'è un {op} in corso: completalo o annullalo prima."),
            format!("A {op} is in progress: finish or abort it first.")
        )
    }

    pub fn undo_confirm(self, branch: &str, what: &str) -> String {
        choose!(
            self,
            format!("Annullare l'ultima operazione su {branch}?\n«{what}»"),
            format!("Undo the last operation on {branch}?\n«{what}»")
        )
    }

    pub fn undo_target(self, short: &str) -> String {
        choose!(
            self,
            format!("Il branch torna su {short}."),
            format!("The branch goes back to {short}.")
        )
    }

    pub fn undo_done(self, what: &str) -> String {
        choose!(self, format!("annullato: {what}"), format!("undone: {what}"))
    }
}
