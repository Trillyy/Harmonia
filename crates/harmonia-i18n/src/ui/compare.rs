//! Confronto tra due revisioni e editor delle regole di esclusione (`.gitignore`).

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    // Confronto
    compare_title => "Confronto", "Compare";
    compare_close_tab => "Chiudi il confronto", "Close the comparison";
    compare_base => "Da", "From";
    compare_target => "A", "To";
    compare_swap => "Scambia i due lati", "Swap the two sides";
    compare_from_merge_base_label => "Dal punto di divergenza", "From where they diverged";
    compare_run => "Confronta", "Compare";
    compare_rev_hint => "branch, tag o SHA", "branch, tag or SHA";
    compare_pick_ref => "Scegli un branch o un tag", "Pick a branch or a tag";
    compare_local => "Branch locali", "Local branches";
    compare_remote => "Branch remoti", "Remote branches";
    compare_tags => "Tag", "Tags";
    compare_empty => "Scegli due branch, tag o commit e premi Confronta. A destra compaiono i file che cambiano passando dal primo al secondo; a sinistra i commit presenti su un solo lato.", "Pick two branches, tags or commits and press Compare. On the right you see the files that change going from the first to the second; on the left the commits that are on one side only.";
    compare_no_merge_base => "Nessun antenato comune: i file sono confrontati direttamente", "No common ancestor: files are compared directly";
    help_compare_merge_base => "Dal punto di divergenza: solo le modifiche fatte sul secondo lato dopo che le due storie si sono separate, come in una pull request (git diff Da...A).\nSenza: tutte le differenze tra i due stati, comprese quelle arrivate nel frattempo sul primo lato (git diff Da A).", "From where they diverged: only the changes made on the second side after the two histories split, as in a pull request (git diff From...To).\nWithout it: every difference between the two states, including what landed on the first side meanwhile (git diff From To).";
    compare_show_in_history => "Clic per mostrarlo nella history", "Click to show it in the history";
    compare_no_files => "Nessun file cambia", "No files change";
    compare_with_head => "Confronta con HEAD", "Compare with HEAD";
    menu_compare => "Confronta branch o commit…", "Compare branches or commits…";

    // .gitignore
    gitignore_title => "File ignorati da Git", "Files ignored by Git";
    gitignore_shared_help => "Alla radice del repository: entra nei commit e vale per chiunque lo cloni.", "At the root of the repository: it is committed and applies to everyone who clones it.";
    gitignore_local_help => "Dentro .git: vale solo per questa copia del repository, non entra nei commit.", "Inside .git: it only applies to this copy of the repository and is never committed.";
    gitignore_save_first => "Salva o annulla prima le modifiche", "Save or cancel your changes first";
    gitignore_empty_hint => "Nessuna regola", "No rules";
    gitignore_syntax => "Una regola per riga: *.log (per estensione), build/ (cartelle), /config.local (solo alla radice), !tieni.log (eccezione), # commento. I file già tracciati non vengono ignorati.", "One rule per line: *.log (by extension), build/ (folders), /config.local (root only), !keep.log (exception), # comment. Files already tracked are not ignored.";
    gitignore_save => "Salva", "Save";
    menu_edit_gitignore => "Modifica .gitignore…", "Edit .gitignore…";
    menu_apply_patch => "Applica patch…", "Apply patch…";
    wc_ignore_menu => "Ignora", "Ignore";
}

impl Tr {
    pub fn compare_from_merge_base(self, merge_base: &str) -> String {
        choose!(
            self,
            format!("File confrontati dal punto di divergenza {merge_base}"),
            format!("Files compared from where they diverged, {merge_base}"),
        )
    }

    pub fn compare_direct(self, merge_base: &str) -> String {
        choose!(
            self,
            format!("File confrontati direttamente (punto di divergenza {merge_base})"),
            format!("Files compared directly (they diverged at {merge_base})"),
        )
    }

    pub fn compare_truncated(self, n: usize) -> String {
        choose!(
            self,
            format!("Mostrati al massimo {n} commit per lato"),
            format!("Showing at most {n} commits per side"),
        )
    }

    pub fn compare_only_in(self, name: &str, n: usize) -> String {
        choose!(
            self,
            format!("Solo in {name}  {n}"),
            format!("Only in {name}  {n}")
        )
    }

    pub fn compare_tab(self, base: &str, target: &str) -> String {
        choose!(
            self,
            format!("Confronto: {base} ↔ {target}"),
            format!("Compare: {base} ↔ {target}"),
        )
    }

    pub fn compare_with(self, name: &str) -> String {
        choose!(
            self,
            format!("Confronta con {name}"),
            format!("Compare with {name}")
        )
    }

    pub fn compare_with_selected(self, short: &str) -> String {
        choose!(
            self,
            format!("Confronta con il commit selezionato ({short})"),
            format!("Compare with the selected commit ({short})"),
        )
    }

    pub fn gitignore_save_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("Salvataggio non riuscito: {e}"),
            format!("Saving failed: {e}")
        )
    }

    pub fn gitignore_exact(self, name: &str) -> String {
        choose!(self, format!("Solo «{name}»"), format!("Only “{name}”"))
    }

    pub fn gitignore_extension(self, ext: &str) -> String {
        choose!(self, format!("Tutti i file .{ext}"), format!("All .{ext} files"),)
    }

    pub fn gitignore_folder(self, dir: &str) -> String {
        choose!(
            self,
            format!("Tutta la cartella {dir}/"),
            format!("The whole {dir}/ folder"),
        )
    }
}
