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
    repo_no_upstream => "nessun upstream", "no upstream";
    repo_new_branch_here => "Nuovo branch da qui…", "New branch from here…";
    repo_merge_into_current => "Merge nel branch corrente", "Merge into the current branch";
    repo_rebase_current_onto => "Rebase del corrente su questo…", "Rebase the current branch onto this…";
    repo_rename => "Rinomina…", "Rename…";
    repo_delete => "Elimina…", "Delete…";
    repo_stash_hint => "Metti da parte le modifiche", "Set changes aside";
    stash_show => "Mostra", "Show";
    stash_untitled => "senza descrizione", "no description";
    branch_is_current => "È già il branch corrente", "It is already the current branch";
    tag_needs_commit => "Serve almeno un commit", "At least one commit is needed";
    sub_all_up_to_date => "I submodule sono già aggiornati", "The submodules are already up to date";
    stash_tooltip => "Clic per vedere il contenuto e applicarlo", "Click to see its contents and apply it";
    undo_run => "Annulla operazione", "Undo operation";
    undo_detached => "Annulla funziona su un branch: HEAD è staccato.", "Undo works on a branch: HEAD is detached.";
    undo_nothing => "Non c'è un'operazione da annullare su questo branch.", "There is no operation to undo on this branch.";
    undo_moved => "Il branch è cambiato nel frattempo: nessuna modifica. Riprova «Annulla ultima operazione».", "The branch changed in the meantime: nothing was changed. Try undoing the last operation again.";
    undo_soft_note => "Le modifiche del commit tornano in stage.", "The commit's changes go back to the stage.";
    undo_keep_note => "I file tornano allo stato precedente. Se dovesse toccare file con modifiche locali, git si ferma senza cambiare niente.", "Files go back to the previous state. If that would touch files with local changes, git stops without changing anything.";
    stash_close => "Chiudi lo stash", "Close the stash";
    stash_apply => "Applica", "Apply";
    stash_pop => "Applica ed elimina", "Apply and delete";
    stash_apply_label => "Applica stash", "Apply stash";
    stash_pop_label => "Applica ed elimina stash", "Apply and delete stash";
    stash_nothing_chosen => "Scegli almeno un file.", "Choose at least one file.";
    stash_conflicts => "Risolvi prima i conflitti: finché ce ne sono git non può creare uno stash.", "Resolve the conflicts first: git cannot create a stash while there are any.";
    stash_nothing => "Niente da mettere da parte: la working copy è pulita.", "Nothing to set aside: the working copy is clean.";
    stash_moved => "La lista degli stash è cambiata nel frattempo: nessuna modifica. Riprova dalla barra laterale aggiornata.", "The stash list changed in the meantime: nothing was changed. Try again from the updated sidebar.";

    // Dialoghi dei branch
    branch_new => "Nuovo branch", "New branch";
    branch_switch => "Passa al nuovo branch", "Switch to the new branch";
    branch_force_delete_warning => "I commit che esistono solo su questo branch non saranno più raggiungibili (restano recuperabili per un po' dal reflog).", "Commits that exist only on this branch will no longer be reachable (they stay recoverable from the reflog for a while).";
    branch_exists => "Esiste già un branch con questo nome", "A branch with this name already exists";
    tag_exists => "Esiste già un tag con questo nome", "A tag with this name already exists";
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
    op_no_conflicts => "nessun conflitto da risolvere: puoi continuare", "no conflicts to resolve: you can continue";
    op_continue => "Continua", "Continue";
    op_skip => "Salta", "Skip";
    op_skip_hint => "Salta il commit corrente e prosegue con i successivi", "Skip the current commit and go on with the next ones";
    op_abort_menu => "Annulla operazione…", "Abort operation…";
    op_abort => "Annulla operazione", "Abort operation";

    // Submodule
    help_submodule => "Submodule: un altro repository contenuto in una cartella di questo, fermo sul commit registrato qui.", "Submodule: another repository inside a folder of this one, pinned to the commit recorded here.";
    sub_not_initialized => "non inizializzato", "not initialized";
    sub_changed => "commit diverso", "different commit";
    sub_open => "Apri come repository", "Open as repository";
    sub_open_missing => "Il submodule non è inizializzato: usa prima «Inizializza e aggiorna».", "The submodule is not initialized: use “Initialize and update” first.";
    sub_update => "Inizializza e aggiorna", "Initialize and update";
    sub_update_all => "Inizializza e aggiorna tutti i submodule", "Initialize and update all submodules";
    help_sub_update => "Scarica il submodule se serve e lo porta sul commit registrato da questo repository (anche i submodule annidati). Modifiche locali nel submodule possono impedirlo.", "Downloads the submodule if needed and moves it to the commit recorded by this repository (nested submodules too). Local changes in the submodule may prevent it.";
    sub_copy_path => "Copia percorso", "Copy path";
    sub_update_label => "Aggiornamento submodule", "Submodule update";

    // Patch
    hist_save_patch => "Salva come patch…", "Save as patch…";
    hist_copy_patch => "Copia come patch", "Copy as patch";
    help_patch => "Patch: il commit come file di testo (formato di git format-patch) da applicare in un altro repository, con autore e messaggio originali.", "Patch: the commit as a text file (git format-patch format) to apply in another repository, with the original author and message.";
    patch_copied => "patch copiata negli appunti", "patch copied to the clipboard";
    patch_filter => "Patch", "Patches";

    // Bisect
    bisect_start_menu => "Bisect: trova dove è nato un problema…", "Bisect: find where a problem started…";
    help_bisect => "Bisect: questo commit è buono (senza il problema), HEAD è cattivo. Git ti porta su commit intermedi da provare e in pochi passi trova il primo commit con il problema.", "Bisect: this commit is good (without the problem), HEAD is bad. Git takes you to commits in between to test and finds the first commit with the problem in a few steps.";
    bisect_mark_good_menu => "Bisect: segna questo commit come buono", "Bisect: mark this commit as good";
    bisect_mark_bad_menu => "Bisect: segna questo commit come cattivo", "Bisect: mark this commit as bad";
    bisect_confirm_note => "Git porterà la working copy su commit intermedi (HEAD staccato). Per ognuno prova se il problema c'è e scegli Buono o Cattivo; con Termina bisect torni dove eri.", "Git will move the working copy to commits in between (detached HEAD). For each one, check whether the problem is there and choose Good or Bad; End bisect takes you back where you were.";
    bisect_run => "Avvia bisect", "Start bisect";
    bisect_dirty => "Ci sono modifiche non salvate: fai un commit o uno stash prima del bisect.", "There are unsaved changes: commit or stash them before the bisect.";
    bisect_good => "Buono", "Good";
    bisect_bad => "Cattivo", "Bad";
    bisect_good_help => "Il problema non c'è in questo commit", "The problem is not in this commit";
    bisect_bad_help => "Il problema c'è in questo commit", "The problem is in this commit";
    bisect_skip_help => "Questo commit non si può provare (es. non compila): git ne sceglie un altro vicino", "This commit can't be tested (e.g. it doesn't build): git picks another one nearby";
    bisect_end_menu => "Termina bisect…", "End bisect…";
    bisect_end_confirm => "Terminare il bisect? La working copy torna dove era prima di iniziarlo.", "End the bisect? The working copy goes back where it was before it started.";
    bisect_end => "Termina bisect", "End bisect";
    bisect_show => "Mostra nella history", "Show in history";
    bisect_in_progress => "Bisect in corso: prova il commit attuale e scegli Buono o Cattivo", "Bisect in progress: test the current commit and choose Good or Bad";
    confirm => "Conferma", "Confirm";
    back => "Indietro", "Back";
    rebase_warning => "Il rebase riscrive i commit: se il branch è già pubblicato, servirà un push forzato e chi lo usa dovrà riallinearsi.", "Rebase rewrites commits: if the branch is already pushed, a force push will be needed and anyone using it will have to realign.";
    stash_drop_warning => "Le modifiche salvate nello stash andranno perse.", "The changes saved in the stash will be lost.";

    // Finestra Stash
    stash_title => "Stash", "Stash";
    stash_intro =>"Mette da parte le modifiche e riporta i file all'ultimo commit.", "Sets changes aside and restores files to the last commit.";
    stash_description_hint => "Descrizione (facoltativa)", "Description (optional)";
    stash_include_untracked => "Includi i file non tracciati", "Include untracked files";
    stash_files => "File da mettere da parte:", "Files to set aside:";
    stash_files_gone => "I file scelti non hanno più modifiche: niente è stato messo da parte.", "The chosen files no longer have changes: nothing was set aside.";
}

impl Tr {
    /// Scheda di un file aperto (history o blame).
    pub fn repo_file_tab(self, title: impl std::fmt::Display) -> String {
        choose!(self, format!("File: {title}"), format!("File: {title}"))
    }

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

    pub fn sub_tooltip(self, url: &str, recorded: &str, checked_out: &str) -> String {
        choose!(
            self,
            format!(
                "URL: {url}\nRegistrato qui: {recorded}\nIn checkout: {checked_out}\n\nClic: apri come repository"
            ),
            format!(
                "URL: {url}\nRecorded here: {recorded}\nChecked out: {checked_out}\n\nClick: open as repository"
            )
        )
    }

    pub fn patch_saved(self, path: &str) -> String {
        choose!(self, format!("salvata in {path}"), format!("saved to {path}"))
    }

    pub fn bisect_confirm(self, good: &str) -> String {
        choose!(
            self,
            format!("Avviare il bisect tra {good} (buono) e HEAD (cattivo)?"),
            format!("Start the bisect between {good} (good) and HEAD (bad)?")
        )
    }

    pub fn bisect_testing(self, commit: &str, remaining: u32, steps: u32) -> String {
        choose!(
            self,
            format!(
                "Bisect: prova il commit {commit} · ancora circa {steps} passi ({remaining} commit possibili)"
            ),
            format!("Bisect: test commit {commit} · about {steps} steps left ({remaining} possible commits)")
        )
    }

    pub fn bisect_found(self, commit: &str) -> String {
        choose!(
            self,
            format!("Bisect: {commit} è il primo commit con il problema"),
            format!("Bisect: {commit} is the first commit with the problem")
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
