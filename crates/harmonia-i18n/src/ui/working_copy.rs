//! Working copy: liste dei file, staging per righe e blocchi, commit, scarto, risoluzione dei conflitti.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    wc_binary_or_not_utf8 => "file binario o non UTF-8", "binary or non-UTF-8 file";
    wc_done => "fatto", "done";
    wc_busy => "Un'altra operazione sul repository è in corso: aspetta che finisca.", "Another operation on the repository is running: wait for it to finish.";
    wc_unstage_all => "Unstage tutto", "Unstage all";
    wc_discard_menu => "Scarta tutto…", "Discard all…";
    wc_stage_all => "Stage tutto", "Stage all";
    wc_files_help => "Ctrl+clic e Maiusc+clic per scegliere più file; ↑ ↓ per spostarsi, Maiusc+↑ ↓ per estendere, Ctrl+A per tutti quelli della lista, Esc per tornare a uno", "Ctrl+click and Shift+click to choose several files; ↑ ↓ to move, Shift+↑ ↓ to extend, Ctrl+A for the whole list, Esc to go back to one";
    wc_no_changes => "Nessuna modifica nella working copy", "No changes in the working copy";
    wc_discard_changes => "Scarta modifiche…", "Discard changes…";
    wc_subject_hint => "Oggetto (riga di riepilogo)", "Subject (summary line)";
    wc_body_hint => "Descrizione (facoltativa)", "Description (optional)";
    wc_recent => "Recenti", "Recent";
    wc_recent_help => "Riusa il messaggio di un commit recente di questo branch", "Reuse the message of a recent commit on this branch";
    wc_recent_none => "Nessun commit", "No commits";
    wc_co_author => "Co-autore", "Co-author";
    wc_co_author_help => "Aggiunge una riga Co-authored-by in fondo al messaggio: GitHub e GitLab mostrano anche questa persona come autrice del commit", "Adds a Co-authored-by line at the end of the message: GitHub and GitLab also show this person as an author of the commit";
    wc_co_author_search => "Cerca nome o email", "Search name or email";
    wc_co_author_saved => "Salvati", "Saved";
    wc_co_author_history => "Dalla history", "From the history";
    wc_co_author_new => "Nuovo co-autore…", "New co-author…";
    wc_co_author_new_title => "Nuovo co-autore", "New co-author";
    wc_co_author_new_help => "Il co-autore viene salvato nelle impostazioni ed è proposto in tutti i repository", "The co-author is saved in the settings and offered in every repository";
    wc_co_author_name => "Nome", "Name";
    wc_co_author_email => "Email", "Email";
    wc_co_author_save => "Salva e aggiungi", "Save and add";
    wc_co_author_forget => "Dimentica", "Forget";
    wc_co_author_exists => "Già salvato: viene solo aggiunto al messaggio", "Already saved: it is only added to the message";
    wc_co_author_invalid => "Servono un nome e un'email (con @), senza < > né a capo", "A name and an email (with @) are needed, without < > or line breaks";
    wc_co_author_email_help => "Per GitHub e GitLab deve essere un'email dell'account della persona, altrimenti il commit non compare sul suo profilo", "For GitHub and GitLab it must be an email of the person's account, otherwise the commit does not show on their profile";
    wc_co_author_none => "Nessun altro autore nella history", "No other authors in the history";
    wc_template_unchanged => "Il messaggio è ancora il modello di commit: completalo", "The message is still the commit template: fill it in";
    wc_subject_missing => "scrivi l'oggetto del commit", "write the commit subject";
    wc_resolve_conflicts_first => "risolvi prima i conflitti", "resolve the conflicts first";
    wc_select_file => "Seleziona un file per vederne le modifiche", "Select a file to see its changes";
    wc_staged => "in stage", "staged";
    wc_unstaged => "non in stage", "unstaged";
    wc_unstage_lines => "Unstage righe", "Unstage lines";
    wc_stage_lines => "Stage righe", "Stage lines";
    wc_discard_lines => "Scarta righe…", "Discard lines…";
    wc_deselect => "Deseleziona", "Deselect";
    wc_whole_binary => "File binario: si mette in stage o si scarta solo per intero", "Binary file: it can only be staged or discarded as a whole";
    wc_nested_repo => "Questa cartella è a sua volta un repository git: con Stage git registrerebbe solo il commit a cui punta, non i suoi file. Per includerlo aggiungilo come submodule (git submodule add <url> <percorso>), oppure ignoralo.", "This folder is itself a git repository: Stage would only record the commit it points to, not its files. To include it, add it as a submodule (git submodule add <url> <path>), or ignore it.";
    wc_nested_repo_entry => "repository annidato", "nested repository";
    wc_folder_empty => "Nessun file da aggiungere: la cartella è vuota o contiene solo file ignorati", "Nothing to add: the folder is empty or contains only ignored files";
    wc_folder_help => "Clic su un file per vederne il contenuto", "Click a file to see its contents";
    wc_stage_folder => "Stage cartella", "Stage folder";
    wc_no_content_diff => "Nessuna differenza di contenuto (solo modalità)", "No content differences (mode only)";
    wc_line_help => "Clic su una riga per sceglierla, Maiusc+clic per un intervallo", "Click a line to choose it, Shift+click for a range";
    wc_whitespace_whole_file => "«Ignora gli spazi» è attivo: si mettono in stage solo file interi (Impostazioni → Diff).", "“Ignore whitespace” is on: only whole files can be staged (Settings → Diff).";
    wc_empty_selection => "Nessuna modifica nella selezione", "No changes in the selection";
    wc_discard => "Scarta", "Discard";
    wc_unstage_hunk => "Unstage blocco", "Unstage hunk";
    wc_stage_hunk => "Stage blocco", "Stage hunk";
    wc_discard_hunk => "Scarta blocco…", "Discard hunk…";
    wc_cannot_undo => "L'operazione non si può annullare.", "This cannot be undone.";

    // Conflitti
    conflict_in_conflict => "in conflitto", "conflicted";
    conflict_all_ours => "Tutto nostro", "All ours";
    conflict_all_ours_hint => "Nostra (ours): la versione del branch corrente. Durante un rebase è invertito: «nostra» è il branch su cui stai riapplicando i commit.", "Ours: the current branch's version. During a rebase it is reversed: “ours” is the branch you are replaying commits onto.";
    conflict_use_ours => "Usa la versione nostra", "Use our version";
    conflict_all_theirs => "Tutto loro", "All theirs";
    conflict_all_theirs_hint => "Loro (theirs): la versione che stai integrando (il branch del merge, il commit del cherry-pick). Durante un rebase è il tuo commit che viene riapplicato.", "Theirs: the version you are integrating (the merged branch, the cherry-picked commit). During a rebase it is your commit being replayed.";
    conflict_use_theirs => "Usa la versione loro", "Use their version";
    conflict_open_tool => "Apri merge tool", "Open merge tool";
    conflict_open_tool_hint => "Il tool configurato in git (merge.tool); Harmonia aspetta che venga chiuso", "The tool configured in git (merge.tool); Harmonia waits until it is closed";
    conflict_mark_resolved => "Segna come risolto", "Mark as resolved";
    conflict_mark_resolved_hint => "Dopo aver modificato il file a mano: controlla che non restino marcatori", "After editing the file by hand: checks that no markers are left";
    conflict_markers_left => "il file contiene ancora marcatori di conflitto", "the file still contains conflict markers";
    conflict_changed_on_disk => "il file è cambiato dopo l'apertura del conflitto: non è stato sovrascritto. È stato riletto: controlla le scelte e salva di nuovo", "the file changed after the conflict was opened: it was not overwritten. It has been read again: check your choices and save again";
    conflict_reading => "Lettura del file…", "Reading the file…";
    conflict_use_buttons => "Usa i pulsanti sopra o il merge tool.", "Use the buttons above or the merge tool.";
    conflict_save_resolved => "Salva e segna come risolto", "Save and mark as resolved";
    conflict_choose_first => "Scegli prima una versione per ogni conflitto.", "Choose a version for every conflict first.";
    wc_nothing_to_discard => "Nessuna modifica da scartare", "No changes to discard";
    conflict_ours => "Nostra", "Ours";
    conflict_theirs => "Loro", "Theirs";
    conflict_ours_then_theirs => "Nostra + loro", "Ours + theirs";
    conflict_theirs_then_ours => "Loro + nostra", "Theirs + ours";
    conflict_base => "base comune", "common base";
    conflict_resolved_label => "Risolto", "Resolved";
    conflict_empty => "(vuoto)", "(empty)";
}

impl Tr {
    /// Esito di uno stage che ha lasciato fuori `n` file ancora da risolvere.
    pub fn wc_stage_except(self, n: usize) -> String {
        choose!(
            self,
            format!("fatto, tranne {} con marcatori di conflitto", self.n_files(n)),
            format!("done, except {} with conflict markers", self.n_files(n))
        )
    }

    pub fn wc_stage_selected(self, n: usize) -> String {
        choose!(
            self,
            format!("Stage selezionati ({n})"),
            format!("Stage selected ({n})")
        )
    }

    pub fn wc_unstage_selected(self, n: usize) -> String {
        choose!(
            self,
            format!("Unstage selezionati ({n})"),
            format!("Unstage selected ({n})")
        )
    }

    pub fn wc_discard_selected(self, n: usize) -> String {
        choose!(
            self,
            format!("Scarta selezionati ({n})…"),
            format!("Discard selected ({n})…")
        )
    }

    pub fn wc_staged_header(self, n: usize) -> String {
        choose!(self, format!("IN STAGE  {n}"), format!("STAGED  {n}"))
    }

    pub fn wc_unstaged_header(self, n: usize) -> String {
        choose!(self, format!("NON IN STAGE  {n}"), format!("UNSTAGED  {n}"))
    }

    pub fn wc_subject_too_long(self, len: usize) -> String {
        choose!(
            self,
            format!("Oggetto lungo {len} caratteri: meglio restare sotto 72"),
            format!("Subject is {len} characters long: better stay under 72")
        )
    }

    pub fn wc_whole_too_large(self, size: &str) -> String {
        choose!(
            self,
            format!("File troppo grande per il diff ({size}): si mette in stage o si scarta solo per intero"),
            format!("File too large to diff ({size}): it can only be staged or discarded as a whole")
        )
    }

    pub fn wc_folder_header(self, n: usize) -> String {
        choose!(
            self,
            format!("Cartella non tracciata: {}", self.n_files(n)),
            format!("Untracked folder: {}", self.n_files(n))
        )
    }

    pub fn wc_folder_more(self, n: usize) -> String {
        choose!(self, format!("…e altri {n}"), format!("…and {n} more"))
    }

    pub fn wc_back_to_folder(self, folder: &str) -> String {
        choose!(self, format!("← {folder}/"), format!("← {folder}/"))
    }

    pub fn wc_chosen_lines(self, n: usize) -> String {
        choose!(
            self,
            self.count(n, "riga scelta", "righe scelte"),
            self.count(n, "line chosen", "lines chosen")
        )
    }

    pub fn wc_discard_tracked(self, n: usize) -> String {
        choose!(
            self,
            format!("Le modifiche non in stage di {} verranno perse:", self.n_files(n)),
            format!("Unstaged changes to {} will be lost:", self.n_files(n))
        )
    }

    pub fn wc_discard_untracked(self, n: usize) -> String {
        choose!(
            self,
            format!("{} non tracciati verranno CANCELLATI dal disco:", self.n_items(n)),
            format!("{} untracked will be DELETED from disk:", self.n_items(n))
        )
    }

    pub fn wc_discard_patch(self, lines: usize, path: impl Display) -> String {
        choose!(
            self,
            format!(
                "{} di {path} verranno riportate allo stato in stage.",
                self.n_changed_lines(lines)
            ),
            format!(
                "{} of {path} will be reset to the staged state.",
                self.n_changed_lines(lines)
            )
        )
    }

    pub fn conflict_by_hunk_unavailable(self, e: impl Display) -> String {
        choose!(
            self,
            format!("Risoluzione per blocchi non disponibile: {e}"),
            format!("Hunk-by-hunk resolution not available: {e}")
        )
    }

    pub fn conflict_progress(self, chosen: usize, total: usize) -> String {
        choose!(
            self,
            format!("{chosen} di {} risolti", self.n_hunks(total)),
            format!("{chosen} of {} resolved", self.n_hunks(total))
        )
    }

    pub fn conflict_number(self, n: usize) -> String {
        choose!(self, format!("Conflitto {n}"), format!("Conflict {n}"))
    }

    pub fn conflict_ours_label(self, label: &str) -> String {
        choose!(self, format!("nostra ({label})"), format!("ours ({label})"))
    }

    pub fn conflict_theirs_label(self, label: &str) -> String {
        choose!(self, format!("loro ({label})"), format!("theirs ({label})"))
    }

    pub fn conflict_hidden_lines(self, n: usize) -> String {
        choose!(
            self,
            format!("… {n} righe senza conflitti …"),
            format!("… {n} lines without conflicts …")
        )
    }
}
