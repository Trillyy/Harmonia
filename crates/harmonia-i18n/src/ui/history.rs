//! History, dettaglio del commit e diff, ricerca e timeline del workspace.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    // History
    order_auto => "automatico", "automatic";
    order_date => "per data", "by date";
    hist_cherry_pick => "Cherry-pick nel branch corrente", "Cherry-pick onto the current branch";
    hist_revert => "Revert (commit che annulla)", "Revert (commit that undoes it)";
    hist_this_commit => "questo commit", "this commit";
    hist_rebase_onto => "Rebase del branch corrente su questo…", "Rebase the current branch onto this…";
    hist_new_branch => "Nuovo branch da qui…", "New branch from here…";
    hist_copy_sha => "Copia SHA", "Copy SHA";
    hist_new_tag => "Nuovo tag qui…", "New tag here…";
    hist_col_message => "Messaggio", "Message";
    hist_col_resize => "Trascina per ridimensionare, doppio clic per la larghezza iniziale", "Drag to resize, double-click for the default width";
    hist_col_columns => "Colonne", "Columns";

    // Dettaglio del commit
    detail_loading => "Caricamento del commit…", "Loading the commit…";
    detail_computing_diff => "Calcolo del diff…", "Computing the diff…";
    detail_no_files => "Nessun file cambiato", "No files changed";
    detail_copy => "Copia", "Copy";
    detail_copy_message => "Copia messaggio", "Copy message";
    detail_author => "Autore", "Author";
    detail_date => "Data", "Date";
    detail_parents => "Genitori", "Parents";
    detail_merge_note => "Merge: i file sono confrontati con il primo genitore", "Merge: files are compared with the first parent";
    detail_file_history => "History del file", "File history";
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

    pub fn detail_bytes(self, n: u64) -> String {
        format!("{n} byte")
    }

    pub fn detail_too_large(self, mb: u64) -> String {
        choose!(
            self,
            format!("File troppo grande per il diff ({mb} MB)"),
            format!("File too large to diff ({mb} MB)")
        )
    }

    pub fn search_status(self, indexed: usize, total: usize, commits: usize) -> String {
        choose!(
            self,
            format!("Indice: {indexed}/{total} repo · {commits} commit"),
            format!("Index: {indexed}/{total} repos · {commits} commits")
        )
    }

    pub fn search_not_indexed(self, n: usize) -> String {
        choose!(
            self,
            format!(" · {n} repo non indicizzati"),
            format!(" · {} not indexed", self.n_repos(n))
        )
    }

    pub fn search_results_for(self, n: usize, text: &str, more: &str) -> String {
        choose!(
            self,
            format!("{} per «{text}»{more}", self.n_results(n)),
            format!("{} for «{text}»{more}", self.n_results(n))
        )
    }

    pub fn search_most_recent(self, shown: usize) -> String {
        choose!(
            self,
            format!(" (mostrati i {shown} più recenti)"),
            format!(" ({shown} most recent shown)")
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
