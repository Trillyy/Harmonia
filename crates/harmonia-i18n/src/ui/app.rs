//! Finestra principale: toolbar, menu Aspetto, dialoghi di pull/push, barra di stato, benvenuto.

use crate::{Tr, choose, strings};

strings! {
    cancel => "Annulla", "Cancel";
    clone_label => "Clone", "Clone";

    // Pull / push del repo aperto
    pull_merge => "Merge (commit di merge se le storie divergono)", "Merge (merge commit if histories diverge)";
    pull_rebase => "Rebase (riapplica i commit locali sopra quelli remoti)", "Rebase (replay local commits on top of remote ones)";
    pull_ff_only => "Solo fast-forward (altrimenti non tocca nulla)", "Fast-forward only (otherwise change nothing)";
    push_detached => "HEAD staccato: passa a un branch prima di pubblicare.", "Detached HEAD: switch to a branch before pushing.";
    push_no_remote => "Nessun remote configurato.", "No remote configured.";
    push_force => "Forza (--force-with-lease)", "Force (--force-with-lease)";
    push_force_warning => "Sovrascrive il branch remoto: i commit pubblicati da altri e non presenti qui andranno persi. Git lo rifiuta se il remote è cambiato dall'ultimo fetch.", "Overwrites the remote branch: commits pushed by others that are not here will be lost. Git refuses if the remote changed since the last fetch.";
    push_remote_label => "Remote", "Remote";
    push_forced => "Push forzato", "Force push";
    net_branch_label => "Branch", "Branch";
    net_set_upstream => "Imposta come upstream", "Set as upstream";
    net_pick_branch => "Scegli tra i branch noti di questo remote", "Pick from this remote's known branches";
    net_new_remote_branch => "Branch nuovo sul remote: verrà creato.", "New branch on the remote: it will be created.";
    net_unknown_remote_branch => "Branch non ancora scaricato: verrà cercato sul remote.", "Branch not fetched yet: it will be looked up on the remote.";
    net_counting => "Conteggio dei commit…", "Counting commits…";
    net_no_branch => "Indica il branch.", "Enter the branch.";
    net_col_local => "Branch locale", "Local branch";
    net_col_remote => "Branch remoto", "Remote branch";
    net_col_track => "Traccia", "Track";
    net_select_all => "Seleziona tutto", "Select all";
    net_current => "corrente", "current";
    net_mode_current => "Integrazione nel branch corrente:", "Integration into the current branch:";
    net_others_ff_only => "Gli altri branch vengono aggiornati solo in fast-forward: se hanno commit non pubblicati restano invariati e l'operazione segnala l'errore.", "Other branches are only fast-forwarded: if they have unpushed commits they stay unchanged and the operation reports the error.";
    net_not_ff => "non in fast-forward: verrà rifiutato", "not a fast-forward: it will be rejected";
    net_new_short => "nuovo sul remote", "new on the remote";
    net_unknown_short => "non ancora scaricato", "not fetched yet";
    net_none_selected => "Seleziona almeno un branch.", "Select at least one branch.";
    net_detached_others => "HEAD staccato: il branch corrente non c'è, ma puoi scegliere gli altri.", "Detached HEAD: there is no current branch, but you can pick the others.";
    net_no_locals => "Nessun branch locale.", "No local branches.";
    fetch_all_remotes => "Tutti i remote", "All remotes";
    fetch_pick_remote => "Fetch di un solo remote", "Fetch a single remote";
    fetch_from_menu => "Fetch da", "Fetch from";
    clone_missing_scope => "Repo del workspace non presenti sul disco", "Workspace repos missing from disk";
    clone_postponed => "Clone non avviato: riprova con «Clona i mancanti» quando l'operazione è finita.", "Clone not started: retry with “Clone missing” once the operation is done.";

    // Toolbar
    network_busy => "Un'operazione di rete è già in corso", "A network operation is already running";
    network_busy_retry => "Aspetta che finisca e riprova: il suo report resta nella barra di stato.", "Wait for it to finish and try again: its report stays in the status bar.";
    fetch_hint => "Fetch: scarica le novità da tutti i remote senza toccare i tuoi branch né i file. Dopo, ↓ mostra quanti commit puoi integrare con pull.", "Fetch: downloads changes from all remotes without touching your branches or files. Afterwards, ↓ shows how many commits you can integrate with pull.";
    pull_all_hint => "Pull di tutti i repo, con anteprima", "Pull all repos, with preview";
    push_all_hint => "Push di tutti i repo, con anteprima", "Push all repos, with preview";
    settings_invalid => "Impostazioni non leggibili: uso quelle predefinite", "Settings could not be read: using the defaults";
    workspaces_invalid => "Workspace non leggibili: l'elenco è vuoto", "Workspaces could not be read: the list is empty";
    file_backup_failed => "Non si è potuto farne una copia: il prossimo salvataggio lo sostituisce.", "It could not be copied: the next save will replace it.";
    pull_hint => "Pull: fetch + integrazione delle novità del remote nel branch corrente (merge, rebase o solo fast-forward).", "Pull: fetch + integration of the remote's changes into the current branch (merge, rebase or fast-forward only).";
    push_hint => "Pubblica il branch corrente (o più branch insieme)", "Push the current branch (or several branches at once)";
    stash_hint => "Metti da parte le modifiche (anche solo alcuni file)", "Set changes aside (even just some files)";
    bulk_ops => "Operazioni di massa…", "Bulk ops…";
    bulk_ops_hint => "Agiscono sui repository di un workspace: si avviano dalla dashboard", "They act on a workspace's repositories: start them from the dashboard";
    repo_path_hint => "Percorso di un repository", "Path of a repository";
    open => "Apri", "Open";
    refresh => "Aggiorna", "Refresh";
    refresh_hint => "Rileggi lo stato", "Reload the status";
    need_repo => "Apri prima un repository.", "Open a repository first.";
    quit_title => "Uscire da Harmonia?", "Quit Harmonia?";
    quit_lost => "Uscendo ora si perde o si interrompe:", "Quitting now loses or interrupts:";
    quit_anyway => "Esci comunque", "Quit anyway";
    quit_theme => "un tema modificato e non salvato", "a theme with unsaved changes";
    quit_git_settings => "identità o merge tool non salvati nelle impostazioni", "unsaved identity or merge tool in the settings";
    clone_open_hint => "Clicca per aprirlo.", "Click to open it.";
    settings_not_saved => "Impostazioni non salvate", "Settings not saved";
    workspaces_not_saved => "Workspace non salvati", "Workspaces not saved";
    need_workspace => "Apri prima un workspace.", "Open a workspace first.";

    // Menu Aspetto
    appearance => "Aspetto", "Appearance";
    mode => "Modalità", "Mode";
    mode_system => "Segui il sistema", "Follow the system";
    mode_light => "Chiaro", "Light";
    mode_dark => "Scuro", "Dark";
    light_theme => "Tema chiaro", "Light theme";
    dark_theme => "Tema scuro", "Dark theme";
    fonts_and_icons => "Caratteri e icone", "Fonts and icons";
    font_text => "Testo", "Text";
    font_code => "Codice", "Code";
    open_fonts_folder => "Apri cartella font", "Open fonts folder";
    open_fonts_folder_hint => "Copia qui file .ttf o .otf: compaiono nell'elenco alla prossima apertura del menu", "Copy .ttf or .otf files here: they appear in the list the next time the menu opens";
    density => "Densità", "Density";
    from_theme => "Dal tema", "From theme";
    density_compact => "Compatta", "Compact";
    density_normal => "Normale", "Normal";
    density_comfortable => "Ariosa", "Comfortable";
    icons => "Icone", "Icons";
    icons_outline => "Contorno", "Outline";
    icons_fill => "Piene", "Filled";
    icons_text => "Solo testo", "Text only";
    language => "Lingua", "Language";
    language_system => "Lingua del sistema", "System language";
    shortcuts_menu => "Scorciatoie da tastiera…", "Keyboard shortcuts…";
    theme_editor_menu => "Editor dei temi…", "Theme editor…";
    open_themes_folder => "Apri cartella temi", "Open themes folder";
    no_fonts => "Nessun font nella cartella", "No fonts in the folder";

    // Barra di stato e benvenuto
    show_report => "Mostra il report", "Show the report";
    ready => "Pronto", "Ready";
    tagline => "Client Git multi-repository", "Multi-repository Git client";
    welcome => "Apri o clona un repository, oppure crea un workspace per lavorare su più repository insieme.", "Open or clone a repository, or create a workspace to work on several repositories together.";
    welcome_start => "Inizia", "Start";
    welcome_workspaces => "Workspace", "Workspaces";
    welcome_recent => "Recenti", "Recent";
    welcome_no_recent => "I repository che apri compariranno qui.", "Repositories you open will appear here.";
    welcome_missing => "non trovato", "not found";
    welcome_missing_hint => "La cartella non esiste più o è stata spostata.", "The folder no longer exists or was moved.";
    welcome_forget => "Togli dall'elenco", "Remove from list";
    welcome_forget_missing => "Togli quelli non trovati", "Remove the missing ones";
    welcome_open_folder => "Apri cartella", "Open folder";
}

impl Tr {
    pub fn file_backup(self, path: impl std::fmt::Display) -> String {
        choose!(
            self,
            format!("Il file di prima è conservato in {path}"),
            format!("The previous file is kept in {path}")
        )
    }

    pub fn pull_of(self, name: &str) -> String {
        format!("Pull {}{name}", self.pick("di ", ""))
    }

    pub fn push_of(self, name: &str) -> String {
        format!("Push {}{name}", self.pick("di ", ""))
    }

    pub fn fetch_of(self, name: &str) -> String {
        format!("Fetch {}{name}", self.pick("di ", ""))
    }

    pub fn commits_to_push(self, n: usize) -> String {
        choose!(
            self,
            format!("{} da pubblicare", self.n_commits(n)),
            format!("{} to push", self.n_commits(n))
        )
    }

    pub fn remote_ahead(self, n: usize) -> String {
        choose!(
            self,
            format!(
                "Il remote ha {} che non hai: fai prima un pull, altrimenti il push verrà rifiutato.",
                self.n_commits(n)
            ),
            format!(
                "The remote has {} you don't have: pull first, otherwise the push will be rejected.",
                self.n_commits(n)
            )
        )
    }

    pub fn net_differs_from_upstream(self, upstream: &str) -> String {
        choose!(
            self,
            format!("Diverso dall'upstream ({upstream}): l'upstream resta invariato salvo la casella sotto."),
            format!(
                "Differs from the upstream ({upstream}): the upstream stays unchanged unless you tick the box below."
            )
        )
    }

    pub fn quit_unsaved(self, repo: &str) -> String {
        choose!(
            self,
            format!("{repo}: testo o scelte non salvati (messaggio di commit, conflitti, .gitignore)"),
            format!("{repo}: unsaved text or choices (commit message, conflicts, .gitignore)")
        )
    }

    pub fn quit_writing(self, repo: &str) -> String {
        choose!(
            self,
            format!("{repo}: un'operazione in corso"),
            format!("{repo}: an operation in progress")
        )
    }

    pub fn commits_to_pull(self, n: usize) -> String {
        choose!(
            self,
            format!("{} da integrare (all'ultimo fetch)", self.n_commits(n)),
            format!("{} to integrate (as of the last fetch)", self.n_commits(n))
        )
    }

    pub fn fetch_remote_of(self, remote: &str, name: &str) -> String {
        format!("Fetch {remote} · {name}")
    }

    pub fn push_set_upstream(self, remote: &str, branch: &str) -> String {
        choose!(
            self,
            format!("Pubblica come {remote}/{branch} e impostalo come upstream"),
            format!("Push as {remote}/{branch} and set it as upstream")
        )
    }

    pub fn theme_status(self, name: &str) -> String {
        choose!(self, format!("Tema: {name}"), format!("Theme: {name}"))
    }

    pub fn palette_bulk_item(self, title: &str) -> String {
        format!("Bulk: {title}…")
    }

    pub fn palette_workspace_item(self, name: &str) -> String {
        format!("Workspace: {name}")
    }

    pub fn palette_recent_item(self, name: &str) -> String {
        choose!(self, format!("Recente: {name}"), format!("Recent: {name}"))
    }

    pub fn palette_repo_item(self, name: &str) -> String {
        format!("Repo: {name}")
    }

    pub fn palette_theme_item(self, name: &str) -> String {
        self.theme_status(name)
    }
}
