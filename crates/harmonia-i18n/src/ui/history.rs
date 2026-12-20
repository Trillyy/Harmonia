//! History, dettaglio del commit e diff, ricerca e timeline del workspace.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    // History
    order_auto => "automatico", "automatic";
    order_date => "per data", "by date";
    hist_cherry_pick => "Cherry-pick nel branch corrente", "Cherry-pick onto the current branch";
    hist_revert => "Revert (commit che annulla)", "Revert (commit that undoes it)";
    hist_already_here => "Il branch corrente è già su questo commit", "The current branch is already on this commit";
    hist_this_commit => "questo commit", "this commit";
    hist_rebase_onto => "Rebase del branch corrente su questo…", "Rebase the current branch onto this…";
    hist_new_branch => "Nuovo branch da qui…", "New branch from here…";
    hist_copy_sha => "Copia SHA", "Copy SHA";
    hist_interactive_rebase => "Rebase interattivo da qui…", "Interactive rebase from here…";
    hist_reset_here => "Reset del branch qui…", "Reset the branch here…";

    // Reset
    reset_soft_help => "Le modifiche dei commit tolti restano nei file e in stage, pronte per un nuovo commit.", "The changes of the removed commits stay in the files and staged, ready for a new commit.";
    reset_mixed_help => "Le modifiche dei commit tolti restano nei file, fuori dallo stage.", "The changes of the removed commits stay in the files, unstaged.";
    reset_hard_help => "File e stage tornano al commit scelto: le modifiche dei commit tolti e quelle non salvate vanno perse.", "Files and stage go back to the chosen commit: the changes of the removed commits and any unsaved changes are lost.";
    reset_hard_dirty => "Le modifiche locali non salvate andranno perse.", "Unsaved local changes will be lost.";
    reset_reflog_note => "I commit tolti restano recuperabili per un po' dalla scheda Reflog.", "Removed commits stay recoverable for a while from the Reflog tab.";
    reset_done => "branch spostato", "branch moved";

    // Rebase interattivo
    rebase_i_label => "Rebase interattivo", "Interactive rebase";
    rebase_i_loading => "Lettura dei commit…", "Reading the commits…";
    rebase_i_intro => "Dal più recente (in alto) al più vecchio. Squash e fixup uniscono un commit a quello sotto; ↑ ↓ cambiano l'ordine.", "From the newest (top) to the oldest. Squash and fixup join a commit into the one below; ↑ ↓ change the order.";
    rebase_i_not_ready => "Cambia prima l'ordine o l'azione di almeno un commit, e completa quelli segnalati.", "First change the order or the action of at least one commit, and complete the ones flagged.";
    rebase_i_run => "Esegui rebase", "Run rebase";
    rebase_i_move_up => "Più in alto: applicato dopo", "Move up: applied later";
    rebase_i_move_down => "Più in basso: applicato prima", "Move down: applied earlier";
    rebase_i_detached => "Il rebase interattivo serve un branch: HEAD è staccato.", "The interactive rebase needs a branch: HEAD is detached.";
    rebase_i_dirty => "Ci sono modifiche non salvate: fai un commit o uno stash prima del rebase interattivo.", "There are unsaved changes: commit or stash them before the interactive rebase.";
    rebase_pick_help => "Tiene il commit così com'è", "Keeps the commit as it is";
    rebase_reword_help => "Tiene il commit e ne cambia il messaggio", "Keeps the commit and changes its message";
    rebase_squash_help => "Unisce il commit a quello sotto, unendo anche i messaggi", "Joins the commit into the one below, combining the messages";
    rebase_fixup_help => "Unisce il commit a quello sotto, tenendo solo il messaggio di quello", "Joins the commit into the one below, keeping only that one's message";
    rebase_drop_help => "Toglie il commit e le sue modifiche", "Removes the commit and its changes";

    // Reflog
    reflog_intro => "Dove è stato HEAD, dal più recente. Clic su una voce per vederne il commit; tasto destro per recuperarlo con un nuovo branch o un reset.", "Where HEAD has been, newest first. Click an entry to see its commit; right-click to recover it with a new branch or a reset.";
    reflog_loading => "Lettura del reflog…", "Reading the reflog…";
    reflog_empty => "Nessuna voce nel reflog", "No reflog entries";
    reflog_close => "Chiudi la scheda Reflog", "Close the Reflog tab";
    reflog_when => "Data", "Date";
    reflog_action => "Azione", "Action";
    reflog_message => "Dettaglio", "Details";
    hist_new_tag => "Nuovo tag qui…", "New tag here…";
    hist_col_message => "Messaggio", "Message";
    hist_col_resize => "Trascina per ridimensionare, doppio clic per la larghezza iniziale", "Drag to resize, double-click for the default width";
    hist_col_columns => "Colonne", "Columns";

    // Filtri della history
    hist_filter_text_hint => "Filtra per messaggio o SHA", "Filter by message or SHA";
    hist_filter_text_help => "Commit il cui oggetto contiene tutte le parole (maiuscole indifferenti), oppure il cui SHA inizia così. Il corpo del messaggio si cerca dalla scheda Ricerca.", "Commits whose subject contains all the words (case-insensitive), or whose SHA starts like this. Search the message body from the Search tab.";
    hist_filter_all_authors => "Tutti gli autori", "All authors";
    hist_filter_all_branches => "Tutti i branch", "All branches";
    hist_filter_head => "HEAD (branch corrente)", "HEAD (current branch)";
    hist_filter_branch_help => "Solo i commit raggiungibili dal branch scelto; il grafo resta visibile", "Only commits reachable from the chosen branch; the graph stays visible";
    hist_filter_path_hint => "File o cartella", "File or folder";
    hist_filter_path_help => "Percorso dalla radice del repo (es. src/main.rs o docs). Premi Invio per mostrare solo i commit che l'hanno modificato.", "Path from the repo root (e.g. src/main.rs or docs). Press Enter to show only the commits that changed it.";
    hist_filter_path_searching => "Ricerca dei commit che modificano il percorso…", "Finding the commits that change the path…";
    hist_filter_path_failed => "Percorso non valido", "Invalid path";
    hist_filter_clear => "Azzera filtri", "Clear filters";
    hist_filter_no_graph => "grafo nascosto con il filtro", "graph hidden while filtering";
    hist_filter_none => "Nessun commit corrisponde ai filtri", "No commits match the filters";
    hist_no_commits => "Nessun commit: il primo comparirà qui.", "No commits yet: the first one will appear here.";
    reset_became_dirty => "Nel frattempo la working copy è cambiata e un reset hard perderebbe le modifiche: non è stato fatto niente.", "The working copy changed in the meantime and a hard reset would lose those changes: nothing was done.";

    // Dettaglio del commit
    detail_loading => "Caricamento del commit…", "Loading the commit…";
    detail_computing_diff => "Calcolo del diff…", "Computing the diff…";
    detail_no_files => "Nessun file cambiato", "No files changed";
    detail_copy => "Copia", "Copy";
    detail_copy_message => "Copia messaggio", "Copy message";
    detail_author => "Autore", "Author";
    detail_committer => "Committer", "Committer";
    detail_sha => "SHA", "SHA";
    detail_date => "Data", "Date";
    detail_author_time => "Ora dell'autore, nel suo fuso", "Author's time, in their time zone";
    detail_commit_date => "Data del commit", "Commit date";
    help_commit_date => "Quando il commit è stato creato nella forma attuale: rebase, amend e cherry-pick la aggiornano, la data dell'autore no. È la data mostrata nelle liste.", "When the commit was created in its current form: rebase, amend and cherry-pick update it, the author's date stays. It is the date shown in the lists.";
    detail_parents => "Genitori", "Parents";
    detail_merge_note => "Merge: i file sono confrontati con il primo genitore", "Merge: files are compared with the first parent";
    hist_is_merge => "Non si può con un commit di merge: ha più genitori e git chiede rispetto a quale agire.", "Not available for a merge commit: it has several parents and git needs to know which one to use.";
    detail_file_history => "History del file", "File history";
    detail_show_large => "Mostra comunque", "Show anyway";
    detail_show_large_help => "Calcola il diff di questo file anche se è grande: può richiedere tempo e memoria", "Compute this file's diff even though it is large: it may take time and memory";
    detail_before => "Prima", "Before";
    detail_after => "Dopo", "After";
    preview_loading => "Caricamento dell'anteprima…", "Loading the preview…";
    preview_previous_page => "Pagina precedente", "Previous page";
    preview_next_page => "Pagina successiva", "Next page";
    preview_no_such_page => "Questa versione non ha questa pagina.", "This version does not have this page.";
    preview_font_empty => "Il font non contiene caratteri che si possano disegnare.", "The font has no characters that can be drawn.";
    preview_pdf_password => "il PDF è protetto da password", "the PDF is password-protected";
    preview_decoder_failed => "contenuto non valido", "invalid content";
    detail_no_content_diff => "Nessuna differenza di contenuto (solo modalità o rename)", "No content differences (mode or rename only)";

    // Ricerca e timeline
    search_index_label => "Indice", "Index";
    search_label => "Ricerca", "Search";
    search_hint => "Parole di oggetto, autore, SHA o ticket · \"frase\" · author: repo: sha:", "Words from subject, author, SHA or ticket · \"phrase\" · author: repo: sha:";
    search_syntax_help => "Tutte le parole devono comparire, in qualsiasi ordine, nell'oggetto o nell'autore.
\"più parole\" tra virgolette: frase esatta.
author:ada · repo:ordini · sha:3f2a restringono a quel campo.
Esempio: JIRA-123 author:ada repo:pagamenti", "Every word must appear, in any order, in the subject or the author.
\"several words\" in quotes: exact phrase.
author:ada · repo:orders · sha:3f2a narrow to that field.
Example: JIRA-123 author:ada repo:payments";
    search_body => "Cerca anche nel corpo dei messaggi", "Also search message bodies";
    search_body_hint => "Cerca anche nel messaggio completo con git log --grep su ogni repo, a ogni pausa di digitazione: più lento", "Also searches the full message with git log --grep on every repo, at every typing pause: slower";
    search_indexing => " · indicizzazione in corso (la ricerca usa la parte pronta)", " · indexing (search uses the part that's ready)";
    timeline_from => "Da", "From";
    timeline_to => "A", "To";
    date_today => "Oggi", "Today";
    date_prev_month => "Mese precedente", "Previous month";
    date_next_month => "Mese successivo", "Next month";
    open_commit_hint => "Doppio clic per aprire il commit", "Double-click to open the commit";
}

impl Tr {
    /// Intestazione della lista dei file di un commit, con il numero.
    pub fn detail_files_header(self, n: usize) -> String {
        choose!(self, format!("FILE  {n}"), format!("FILES  {n}"))
    }

    pub fn hist_first_page(self, ms: u128) -> String {
        choose!(
            self,
            format!(" · prima pagina {ms} ms"),
            format!(" · first page {ms} ms")
        )
    }

    pub fn hist_loading(self, n: &str, first: &str) -> String {
        choose!(
            self,
            format!("{n} commit · caricamento…{first}"),
            format!("{n} commits · loading…{first}")
        )
    }

    pub fn hist_loaded(self, n: &str, order: &str, ms: u128, first: &str, cols: u16) -> String {
        choose!(
            self,
            format!("{n} commit · {order} · caricati in {ms} ms{first} · {cols} colonne max"),
            format!("{n} commits · {order} · loaded in {ms} ms{first} · {cols} columns max")
        )
    }

    pub fn hist_filtered(self, shown: &str, n: &str, scanning: bool) -> String {
        choose!(
            self,
            format!(
                "{shown} di {n} commit · {}",
                if scanning {
                    "filtro in corso…"
                } else {
                    "filtrati"
                }
            ),
            format!(
                "{shown} of {n} commits · {}",
                if scanning { "filtering…" } else { "filtered" }
            )
        )
    }

    pub fn hist_count(self, n: &str) -> String {
        choose!(self, format!("{n} commit"), format!("{n} commits"))
    }

    pub fn hist_cancelled(self, n: &str) -> String {
        choose!(
            self,
            format!("{n} commit · annullato"),
            format!("{n} commits · cancelled")
        )
    }

    pub fn hist_error(self, e: impl Display) -> String {
        choose!(self, format!("errore: {e}"), format!("error: {e}"))
    }

    pub fn hist_merge_into_current(self, what: &str) -> String {
        choose!(
            self,
            format!("Merge di {what} nel branch corrente"),
            format!("Merge {what} into the current branch")
        )
    }

    pub fn hist_delete_tag(self, name: &str) -> String {
        choose!(
            self,
            format!("Elimina il tag {name}…"),
            format!("Delete tag {name}…")
        )
    }

    pub fn detail_truncated(self, rows: usize) -> String {
        choose!(
            self,
            format!("diff troncato a {rows} righe"),
            format!("diff truncated to {rows} lines")
        )
    }

    pub fn detail_binary(self, old: &str, new: &str) -> String {
        choose!(
            self,
            format!("File binario: {old} → {new}"),
            format!("Binary file: {old} → {new}")
        )
    }

    pub fn preview_page(self, page: usize, pages: usize) -> String {
        choose!(
            self,
            format!("Pagina {page} di {pages}"),
            format!("Page {page} of {pages}")
        )
    }

    pub fn preview_failed(self, side: &str, e: impl Display) -> String {
        choose!(
            self,
            format!("{side}: file non leggibile ({e})"),
            format!("{side}: unreadable file ({e})")
        )
    }

    pub fn preview_too_large(self, side: &str, bytes: u64) -> String {
        let size = self.detail_bytes(bytes);
        choose!(
            self,
            format!("{side}: file troppo grande per l'anteprima ({size})"),
            format!("{side}: file too large to preview ({size})")
        )
    }

    pub fn detail_bytes(self, n: u64) -> String {
        const UNITS: [(&str, u64); 4] = [("TB", 1 << 40), ("GB", 1 << 30), ("MB", 1 << 20), ("KB", 1 << 10)];
        let Some((unit, size)) = UNITS.into_iter().find(|(_, size)| n >= *size) else {
            return format!("{n} B");
        };
        let (whole, tenth) = (n / size, n % size * 10 / size);
        let point = choose!(self, ',', '.');
        format!("{whole}{point}{tenth} {unit}")
    }

    pub fn detail_too_large(self, size: &str) -> String {
        choose!(
            self,
            format!("File troppo grande per il diff ({size})"),
            format!("File too large to diff ({size})")
        )
    }

    pub fn search_status(self, indexed: usize, total: usize, commits: usize) -> String {
        choose!(
            self,
            format!("Indice: {indexed}/{total} repo · {commits} commit"),
            format!("Index: {indexed}/{total} repos · {commits} commits")
        )
    }

    pub fn search_unreadable(self, n: usize) -> String {
        choose!(
            self,
            format!("{n} repo {}", if n == 1 { "non letto" } else { "non letti" }),
            format!("{} could not be read", self.n_repos(n))
        )
    }

    pub fn search_results_for(self, n: usize, text: &str, more: &str) -> String {
        choose!(
            self,
            format!("{} per «{text}»{more}", self.n_results(n)),
            format!("{} for «{text}»{more}", self.n_results(n))
        )
    }

    pub fn file_history_capped(self, limit: usize) -> String {
        choose!(
            self,
            format!("{} (solo i più recenti)", self.n_commits(limit)),
            format!("{} (most recent only)", self.n_commits(limit))
        )
    }

    pub fn file_blame_at(self, commit: &str) -> String {
        choose!(
            self,
            format!("versione di {commit}"),
            format!("version at {commit}")
        )
    }

    pub fn search_most_recent(self, shown: usize) -> String {
        choose!(
            self,
            format!(" (mostrati i {shown} più recenti)"),
            format!(" ({shown} most recent shown)")
        )
    }

    pub fn search_capped(self, repos: usize, limit: usize) -> String {
        choose!(
            self,
            format!("{}: solo i {limit} commit più recenti", self.n_repos(repos)),
            format!("{}: only the {limit} most recent commits", self.n_repos(repos))
        )
    }

    pub fn search_body_results(self, text: &str, n: usize) -> String {
        choose!(
            self,
            format!("Nel corpo dei messaggi, «{text}»: {}", self.n_results(n)),
            format!("In message bodies, «{text}»: {}", self.n_results(n))
        )
    }

    pub fn timeline_summary(self, n: usize) -> String {
        choose!(
            self,
            format!("{} su tutti i repo (branch locali e remoti)", self.n_commits(n)),
            format!(
                "{} across all repos (local and remote branches)",
                self.n_commits(n)
            )
        )
    }
}

impl Tr {
    pub fn reset_title(self, branch: &str, short: &str) -> String {
        choose!(
            self,
            format!("Reset di {branch} su {short}"),
            format!("Reset {branch} to {short}")
        )
    }

    pub fn reset_title_detached(self, short: &str) -> String {
        choose!(
            self,
            format!("Reset di HEAD su {short}"),
            format!("Reset HEAD to {short}")
        )
    }

    pub fn reset_label(self, short: &str) -> String {
        choose!(self, format!("Reset su {short}"), format!("Reset to {short}"))
    }

    pub fn reset_leaving(self, n: usize) -> String {
        choose!(
            self,
            format!("{n} commit escono dal branch."),
            format!("{n} commits leave the branch.")
        )
    }

    pub fn reset_entering(self, n: usize) -> String {
        choose!(
            self,
            format!("Il branch avanza di {n} commit."),
            format!("The branch moves forward by {n} commits.")
        )
    }

    pub fn reset_published(self, n: usize) -> String {
        choose!(
            self,
            format!("{n} di questi sono già pubblicati: servirà un push forzato."),
            format!("{n} of these are already published: a force push will be needed.")
        )
    }

    pub fn rebase_i_title(self, short: &str) -> String {
        choose!(
            self,
            format!("Rebase interattivo da {short}"),
            format!("Interactive rebase from {short}")
        )
    }

    pub fn rebase_i_published(self, n: usize) -> String {
        choose!(
            self,
            format!("Riscrive {n} commit già pubblicati: servirà un push forzato."),
            format!("Rewrites {n} already published commits: a force push will be needed.")
        )
    }
}
