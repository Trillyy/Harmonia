//! Finestra Impostazioni.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    settings_title => "Impostazioni", "Settings";
    browse => "Sfoglia…", "Browse…";

    sec_general => "Generale", "General";
    sec_appearance => "Aspetto", "Appearance";
    sec_git => "Git", "Git";
    sec_diff => "Diff", "Diff";
    sec_network => "Rete e job", "Network and jobs";
    sec_bulk => "Operazioni di massa", "Bulk operations";
    sec_commands => "Comandi", "Commands";
    sec_shortcuts => "Scorciatoie", "Shortcuts";
    sec_advanced => "Avanzate", "Advanced";

    // Comandi
    set_force_color => "Output dei comandi a colori", "Colored command output";
    set_force_color_note => "Chiede ai programmi di colorare l'output anche se non scrivono in un terminale (FORCE_COLOR, CLICOLOR_FORCE, CARGO_TERM_COLOR; per Maven -Dstyle.color=always in MAVEN_OPTS). Altri strumenti possono avere un'opzione propria. I colori vengono dal tema. Vale anche per i programmi lanciati da uno script: se lo script ne salva l'output in un file o in una variabile, ci finiscono i codici di colore; in quel caso spegni l'opzione o imposta FORCE_COLOR=0 nelle variabili del repo.", "Asks programs to color their output even when not writing to a terminal (FORCE_COLOR, CLICOLOR_FORCE, CARGO_TERM_COLOR; for Maven -Dstyle.color=always in MAVEN_OPTS). Other tools may have their own option. Colors come from the theme. It also applies to programs run by a script: if the script saves their output to a file or variable, the color codes end up there; in that case turn the option off or set FORCE_COLOR=0 in the repo's variables.";
    set_terminal => "Terminale", "Terminal";
    set_terminal_hint => "Terminale del sistema", "System terminal";
    set_terminal_note => "Comando eseguito nella cartella del repository o del workspace, es. «wt -d .» o «alacritty». Se vuoto si usa il terminale del sistema.", "Command run in the repository or workspace folder, e.g. “wt -d .” or “alacritty”. If empty, the system terminal is used.";
    set_global_env_note => "Passate a ogni comando personalizzato, prima di quelle del workspace e del repository, che possono sostituirle.", "Passed to every custom command, before those of the workspace and repository, which can replace them.";
    set_global_env_none => "Nessuna variabile globale.", "No global variables.";
    set_global_env_edit => "Modifica variabili…", "Edit variables…";

    // Generale
    set_startup => "All'avvio", "On startup";
    set_startup_last => "Riapri l'ultimo workspace", "Reopen the last workspace";
    set_startup_welcome => "Mostra la schermata iniziale", "Show the start screen";
    set_dates => "Date", "Dates";
    set_dates_relative => "Relative (3 min fa, 2 g fa)", "Relative (3 min ago, 2 d ago)";
    set_dates_absolute => "Data e ora", "Date and time";

    // Aspetto
    set_zoom => "Zoom", "Zoom";
    set_theme_covered => "Il workspace attivo ha un tema suo, che copre modalità e temi scelti qui: si toglie dal menu del workspace nella barra laterale.", "The active workspace has its own theme, which covers the mode and themes chosen here: remove it from the workspace's menu in the sidebar.";
    set_open_theme_editor => "Apri l'editor dei temi…", "Open the theme editor…";

    // Git
    set_identity => "Identità", "Identity";
    set_identity_help => "Nome ed email scritti nei commit (user.name, user.email).", "Name and email written into commits (user.name, user.email).";
    set_identity_global => "Per tutti i repository (globale)", "For all repositories (global)";
    set_identity_repo => "Solo per il repository aperto", "Only for the open repository";
    set_identity_repo_hint => "vuoto = usa quella globale", "empty = use the global one";
    set_identity_no_repo => "Apri un repository per impostare un'identità solo per lui.", "Open a repository to set an identity just for it.";
    set_git_name => "Nome", "Name";
    set_git_email => "Email", "Email";
    set_merge_tool => "Merge tool (merge.tool)", "Merge tool (merge.tool)";
    set_merge_tool_hint => "es. vscode, meld, kdiff3, vimdiff", "e.g. vscode, meld, kdiff3, vimdiff";
    set_git_save => "Salva nella configurazione di git", "Save to the git configuration";
    set_git_loading => "Lettura della configurazione di git…", "Reading the git configuration…";
    set_git_saved => "Configurazione di git salvata", "Git configuration saved";
    set_git_unsaved => "Identità o merge tool hanno modifiche non salvate: chiudendo le impostazioni si perdono.", "Identity or merge tool have unsaved changes: closing the settings loses them.";
    set_defaults => "Valori predefiniti", "Defaults";
    set_pull_mode => "Pull", "Pull";
    set_signoff => "Sign-off attivo nei nuovi commit", "Sign-off enabled in new commits";
    set_subject_limit => "Avviso se l'oggetto del commit supera", "Warn when the commit subject exceeds";
    set_characters => "caratteri", "characters";

    // Diff
    set_ignore_ws => "Ignora gli spazi", "Ignore whitespace";
    set_ignore_ws_help => "Le righe che differiscono solo per spazi non compaiono come modificate. Nella working copy, con questa opzione attiva, si mettono in stage solo file interi.", "Lines that differ only in whitespace are not shown as changed. In the working copy, with this option on, only whole files can be staged.";
    set_context => "Righe di contesto", "Context lines";

    // Rete e job
    set_timeout => "Timeout di fetch, pull, push e clone", "Fetch, pull, push and clone timeout";
    set_seconds => "secondi", "seconds";
    set_jobs => "Operazioni contemporanee", "Concurrent operations";
    set_jobs_auto => "Automatico", "Automatic";
    set_jobs_restart => "Vale dal prossimo avvio.", "Takes effect on the next start.";

    // Operazioni di massa
    set_skip_dirty => "«Salta i repo con modifiche locali» attivo di default", "“Skip repos with local changes” on by default";
    set_scan_depth => "Profondità della ricerca di repository in una cartella", "Depth of the repository search in a folder";
    set_levels => "livelli", "levels";
    set_clone_dir => "Cartella proposta per i clone", "Suggested folder for clones";

    // Avanzate
    set_folders => "Cartelle", "Folders";
    set_open_config => "Configurazione", "Configuration";
    set_open_logs => "Log", "Logs";
    set_open_cache => "Cache", "Cache";
    set_diagnostics => "Diagnostica", "Diagnostics";
    set_show_metrics => "Mostra i tempi di caricamento nella status bar", "Show loading times in the status bar";
    set_reset => "Ripristina le impostazioni predefinite…", "Restore default settings…";
    set_reset_confirm => "Conferma: ripristina", "Confirm: restore";
    set_reset_note => "Tornano ai valori predefiniti tutte le impostazioni di questa finestra. Workspace, layout dei pannelli e temi personali restano.", "All settings in this window go back to their defaults. Workspaces, panel layouts and personal themes stay.";
}

impl Tr {
    pub fn set_jobs_auto_n(self, n: usize) -> String {
        choose!(self, format!("Automatico ({n})"), format!("Automatic ({n})"))
    }

    pub fn set_git_error(self, e: impl Display) -> String {
        choose!(self, format!("Errore di git: {e}"), format!("Git error: {e}"))
    }
}
