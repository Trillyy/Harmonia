//! Dashboard del workspace e barra laterale dei workspace.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    // Dashboard
    dash_status_label => "Stato", "Status";
    dash_tab_search => "Ricerca", "Search";
    dash_filter_hint => "Filtra per nome, branch, tag", "Filter by name, branch, tag";
    dash_filter_help => "Più parole: devono comparire tutte (nome, branch o tag)", "Several words: all must appear (name, branch or tag)";
    dash_no_match => "Nessun repo corrisponde al filtro.", "No repository matches the filter.";
    dash_clear_filters => "Azzera filtro", "Clear filter";
    dash_no_selection_short => "Nessuna selezione", "No selection";
    dash_no_selection => "Nessuna selezione: le operazioni di massa agiscono su tutto il workspace", "No selection: bulk operations act on the whole workspace";
    dash_no_selection_filtered => "Nessuna selezione: le operazioni di massa agiscono sui repo che passano il filtro", "No selection: bulk operations act on the repos matching the filter";
    dash_select_all => "Tutti", "All";
    dash_select_all_hint => "Seleziona i repo visibili, con il filtro applicato (Ctrl+A)", "Select the visible repos, with the filter applied (Ctrl+A)";
    dash_select_none => "Nessuno", "None";
    dash_selection_help => "Ctrl+clic e Maiusc+clic per selezionare più repo, Ctrl+A per selezionarli tutti; doppio clic per aprirne uno", "Ctrl+click and Shift+click to select several repos, Ctrl+A to select them all; double-click to open one";
    dash_empty => "Nessun repository: aggiungili dal menu del workspace nella barra laterale.", "No repositories: add them from the workspace menu in the sidebar.";
    dash_menu_sync => "Sync (avanti/indietro)", "Sync (ahead/behind)";
    dash_menu_last_fetch => "Ultimo fetch", "Last fetch";
    dash_menu_last_commit => "Ultimo commit", "Last commit";
    dash_never => "mai", "never";
    dash_no_upstream => "nessun upstream", "no upstream";
    dash_loading => "lettura…", "loading…";
    dash_error => "errore", "error";
    dash_clean => "pulito", "clean";
    ago_now => "adesso", "now";

    // Barra laterale dei workspace
    ws_new => "Nuovo workspace", "New workspace";
    ws_scanning => "Ricerca dei repository…", "Searching for repositories…";
    ws_none => "Nessun workspace", "No workspaces";
    ws_add_folder => "Aggiungi repo da cartella…", "Add repos from folder…";
    ws_add_url => "Aggiungi da URL…", "Add from URL…";
    ws_import_manifest => "Importa da manifest…", "Import from manifest…";
    ws_rename_menu => "Rinomina…", "Rename…";
    ws_set_folder_menu => "Cartella del workspace…", "Workspace folder…";
    ws_set_folder_title => "Cartella del workspace", "Workspace folder";
    ws_set_folder_note => "È la cartella in cui si apre il terminale del workspace. Se vuota si usa quella che contiene tutti i repo.", "The folder where the workspace terminal opens. If empty, the one containing all the repos is used.";
    terminal_no_folder => "I repo del workspace non hanno una cartella in comune: scegline una con «Cartella del workspace…»", "The workspace's repos have no folder in common: choose one with “Workspace folder…”";
    ws_theme => "Tema del workspace", "Workspace theme";
    ws_global_theme => "Tema globale", "Global theme";
    ws_identity => "Identità git", "Git identity";
    ws_identity_none => "Nessuna: si usa l'identità globale o quella di ogni repo", "None: the global identity or each repo's own is used";
    ws_identity_apply => "Imposta nei repo…", "Set in the repos…";
    ws_identity_forget => "Dimentica", "Forget";
    ws_identity_forget_help => "Il workspace non la ricorda più e non la scrive nei repo clonati in seguito. I repo dove è già impostata la mantengono.", "The workspace no longer remembers it and won't write it into repos cloned later. Repos where it's already set keep it.";
    ws_delete_menu => "Elimina workspace…", "Delete workspace…";
    ws_empty_hint => "vuoto: tasto destro sul nome", "empty: right-click the name";
    ws_remove_repo => "Rimuovi dal workspace", "Remove from workspace";
    ws_add_hint => "Nuovo workspace o repository singolo", "New workspace or single repository";

    // Repository singoli nella barra laterale
    single_section => "REPOSITORY", "REPOSITORIES";
    // Intestazioni delle sezioni della barra laterale e della working copy
    sec_workspaces => "WORKSPACE", "WORKSPACES";
    sec_branches => "BRANCH", "BRANCHES";
    sec_remotes => "REMOTE", "REMOTES";
    sec_tags => "TAG", "TAGS";
    sec_stash => "STASH", "STASH";
    sec_submodules => "SUBMODULE", "SUBMODULES";
    sec_commit => "COMMIT", "COMMIT";
    single_add => "Aggiungi repository…", "Add repository…";
    single_add_title => "Aggiungi repository alla barra laterale", "Add repository to the sidebar";
    single_add_note => "Il repository compare nella barra laterale da solo, fuori dai workspace.", "The repository appears in the sidebar on its own, outside any workspace.";
    single_path => "Percorso del repository", "Repository path";
    single_path_hint => "C:\\percorso\\del\\repository", "C:\\path\\to\\repository";
    single_add_button => "Aggiungi", "Add";
    single_move_to => "Sposta in workspace", "Move to workspace";
    single_convert => "Converti in workspace", "Convert to workspace";
    single_remove => "Rimuovi dalla barra laterale", "Remove from sidebar";
    ws_name => "Nome", "Name";
    ws_name_hint => "es. ecommerce-platform (dal manifest se vuoto)", "e.g. ecommerce-platform (from the manifest if empty)";
    ws_scan_folder => "Cartella da scansionare (opzionale)", "Folder to scan (optional)";
    ws_scan_folder_hint => "C:\\percorso\\dei\\microservizi", "C:\\path\\to\\microservices";
    ws_manifest_optional => "Manifest harmonia.toml (opzionale)", "harmonia.toml manifest (optional)";
    ws_manifest_hint => "C:\\percorso\\harmonia.toml", "C:\\path\\harmonia.toml";
    ws_create => "Crea", "Create";
    ws_add_folder_title => "Aggiungi repository da cartella", "Add repositories from folder";
    ws_folder => "Cartella", "Folder";
    ws_folder_hint => "C:\\percorso\\dei\\repository", "C:\\path\\to\\repositories";
    ws_scan_busy => "Una ricerca di repository è già in corso: aspetta che finisca.", "A repository search is already running: wait for it to finish.";
    ws_search_and_add => "Cerca e aggiungi", "Search and add";
    ws_add_url_title => "Aggiungi e clona da URL", "Add and clone from URLs";
    ws_destination => "Cartella di destinazione", "Destination folder";
    ws_destination_hint => "C:\\percorso\\dei\\servizi", "C:\\path\\to\\services";
    ws_urls_label => "Un URL per riga (HTTPS o SSH):", "One URL per line (HTTPS or SSH):";
    ws_add_and_clone => "Aggiungi e clona", "Add and clone";
    ws_import_title => "Importa da manifest", "Import from manifest";
    ws_manifest_file => "File harmonia.toml", "harmonia.toml file";
    ws_import => "Importa", "Import";
    ws_rename_title => "Rinomina workspace", "Rename workspace";
    ws_rename => "Rinomina", "Rename";
    ws_delete_title => "Elimina workspace", "Delete workspace";
    ws_delete_note => "I repository sul disco non vengono toccati.", "Repositories on disk are not touched.";
    ws_delete => "Elimina", "Delete";
}

impl Tr {
    pub fn dash_scope_all(self, n: usize) -> String {
        choose!(
            self,
            format!("Su tutti i {n} repo del workspace"),
            format!("On all {n} workspace repos")
        )
    }

    pub fn dash_scope_filtered(self, n: usize) -> String {
        choose!(
            self,
            format!("Su {} (filtro attivo)", self.n_repos(n)),
            format!("On {} (filter active)", self.n_repos(n))
        )
    }

    pub fn dash_scope_selected(self, n: usize) -> String {
        choose!(
            self,
            format!("Su {}", self.n_selected_repos(n)),
            format!("On {}", self.n_selected_repos(n))
        )
    }

    pub fn dash_summary(self, repos: usize, dirty: usize, behind: usize) -> String {
        choose!(
            self,
            format!("{repos} repo · {dirty} con modifiche · {behind} indietro"),
            format!("{} · {dirty} with changes · {behind} behind", self.n_repos(repos))
        )
    }

    pub fn dash_summary_loading(self, n: usize) -> String {
        choose!(self, format!(" · lettura di {n}…"), format!(" · loading {n}…"))
    }

    pub fn dash_summary_time(self, ms: u128) -> String {
        choose!(
            self,
            format!(" · stato in {ms} ms"),
            format!(" · status in {ms} ms")
        )
    }

    pub fn dash_clone_missing(self, n: usize) -> String {
        choose!(
            self,
            format!("Clona i mancanti ({n})"),
            format!("Clone missing ({n})")
        )
    }

    pub fn dash_upstream_not_found(self, name: &str) -> String {
        choose!(self, format!("{name} non trovato"), format!("{name} not found"))
    }

    pub fn dash_in_sync_with(self, name: &str) -> String {
        choose!(
            self,
            format!("allineato con {name}"),
            format!("in sync with {name}")
        )
    }

    pub fn ago_minutes(self, n: i64) -> String {
        choose!(self, format!("{n} min fa"), format!("{n} min ago"))
    }

    pub fn ago_hours(self, n: i64) -> String {
        choose!(self, format!("{n} h fa"), format!("{n} h ago"))
    }

    pub fn ago_days(self, n: i64) -> String {
        choose!(self, format!("{n} g fa"), format!("{n} d ago"))
    }

    pub fn ws_not_a_folder(self, folder: &str) -> String {
        choose!(
            self,
            format!("{folder} non è una cartella"),
            format!("{folder} is not a folder")
        )
    }

    /// Esito di un'importazione: `3 repo aggiunti, 1 già presenti, …`.
    pub fn ws_import_result(
        self,
        added: usize,
        existing: usize,
        to_clone: usize,
        unreadable: usize,
    ) -> String {
        let mut text = choose!(
            self,
            format!("{added} repo aggiunti"),
            format!("{} added", self.n_repos(added))
        );
        if existing > 0 {
            text.push_str(&choose!(
                self,
                format!(", {existing} già presenti"),
                format!(", {existing} already present")
            ));
        }
        if to_clone > 0 {
            text.push_str(&choose!(
                self,
                format!(", {to_clone} da clonare"),
                format!(", {to_clone} to clone")
            ));
        }
        if unreadable > 0 {
            text.push_str(&choose!(
                self,
                format!(", {unreadable} cartelle illeggibili"),
                format!(", {unreadable} unreadable folders")
            ));
        }
        text
    }

    pub fn single_add_open(self, name: &str) -> String {
        choose!(self, format!("Aggiungi «{name}»"), format!("Add “{name}”"))
    }

    pub fn single_removed(self, path: impl Display) -> String {
        choose!(
            self,
            format!("{path} rimosso dalla barra laterale"),
            format!("{path} removed from the sidebar")
        )
    }

    pub fn single_not_a_repo(self, path: impl Display) -> String {
        choose!(
            self,
            format!("{path} non è un repository git"),
            format!("{path} is not a git repository")
        )
    }

    pub fn ws_repo_removed(self, path: impl Display) -> String {
        choose!(
            self,
            format!("{path} rimosso dal workspace"),
            format!("{path} removed from the workspace")
        )
    }

    pub fn ws_scan_depth(self, depth: usize) -> String {
        choose!(
            self,
            format!("Ricerca fino a {depth} livelli; salta node_modules, target, cartelle nascoste."),
            format!("Searches up to {depth} levels deep; skips node_modules, target, hidden folders.")
        )
    }

    pub fn ws_to_clone_into(self, n: usize, folder: &str) -> String {
        choose!(
            self,
            format!("{n} da clonare in {folder}"),
            format!("{n} to clone into {folder}")
        )
    }

    pub fn ws_urls_skipped(self, n: usize) -> String {
        choose!(
            self,
            format!("{n} URL ignorati: cartella non riconosciuta o già usata da un altro URL"),
            format!("{n} URLs ignored: folder not recognized or already used by another URL")
        )
    }

    pub fn ws_delete_confirm(self, name: &str) -> String {
        choose!(
            self,
            format!("Eliminare il workspace «{name}»?"),
            format!("Delete the workspace «{name}»?")
        )
    }
}
