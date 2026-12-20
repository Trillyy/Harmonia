//! Comandi personalizzati e variabili d'ambiente: finestra di modifica, pannello di output, menu.

use crate::{Tr, choose, strings};

strings! {
    tools_menu => "Comandi e variabili…", "Commands and variables…";
    tools_run_menu => "Comandi", "Commands";
    tools_toolbar_hint => "Lancia i comandi configurati nel repository aperto o, in dashboard, su tutti i repo del workspace", "Run the configured commands in the open repository or, in the dashboard, on all the workspace's repos";
    tools_none => "Nessun comando definito", "No commands defined";
    tools_free_command => "Comando libero…", "Free command…";
    tools_free_title => "Esegui un comando nel repository", "Run a command in the repository";
    tools_run => "Esegui", "Run";
    tools_env_heading => "Variabili d'ambiente", "Environment variables";
    tools_env_note => "Valgono per i comandi lanciati da Harmonia, non per git. Un valore può citare con ${NOME} una variabile definita più sopra (l'ordine conta) o del sistema, es. PATH = ${JAVA_HOME}\\bin;${PATH}.", "They apply to commands run from Harmonia, not to git. A value can refer with ${NAME} to a variable defined above it (order matters) or to a system one, e.g. PATH = ${JAVA_HOME}/bin:${PATH}.";
    tools_commands_heading => "Comandi", "Commands";
    tools_commands_note => "Girano con la shell del sistema nella cartella del repository.", "They run with the system shell in the repository folder.";
    tools_repo_note => "Valgono per questo repository, da solo e in ogni workspace che lo contiene. Un comando o una variabile con lo stesso nome di uno del workspace lo sostituisce.", "They apply to this repository, on its own and in every workspace that contains it. A command or variable with the same name as one of the workspace replaces it.";
    tools_add_var => "Aggiungi variabile", "Add variable";
    tools_add_command => "Aggiungi comando", "Add command";
    tools_var_name_hint => "NOME", "NAME";
    tools_value_hint => "valore", "value";
    tools_command_name_hint => "nome", "name";
    tools_command_empty => "manca il comando", "the command is missing";
    tools_remove => "Rimuovi", "Remove";
    tools_move_up => "Sposta su", "Move up";
    tools_move_down => "Sposta giù", "Move down";
    tools_overridden => "sostituito da una definizione più specifica", "replaced by a more specific definition";
    tools_global_title => "Variabili d'ambiente globali", "Global environment variables";
    tools_global_note => "Valgono per ogni comando lanciato da Harmonia, in ogni repository e workspace. Una variabile con lo stesso nome in un workspace o in un repository la sostituisce.", "They apply to every command run from Harmonia, in every repository and workspace. A variable with the same name in a workspace or repository replaces it.";
    tools_global_level => "Variabili globali (Impostazioni)", "Global variables (Settings)";
    tools_save => "Salva", "Save";
    tools_discard => "Le modifiche a comandi e variabili non sono salvate. Chiudere comunque?", "Changes to commands and variables are not saved. Close anyway?";
    tools_running => "in corso…", "running…";
    tools_succeeded => "completato", "completed";
    tools_cancelled => "annullato", "cancelled";
    tools_rerun => "Rilancia", "Run again";
    tools_copy_line => "Copia riga", "Copy line";
    tools_copy_output => "Copia l'output", "Copy output";
    tools_close_output => "Chiudi l'output", "Close output";
    tools_busy => "un comando è già in corso in questo repository", "a command is already running in this repository";
    tools_no_output => "Nessun output.", "No output.";
    tools_saved_commands => "Comandi del workspace", "Workspace commands";
}

impl Tr {
    pub fn tools_title_of(self, name: &str) -> String {
        choose!(
            self,
            format!("Comandi e variabili · {name}"),
            format!("Commands and variables · {name}")
        )
    }

    pub fn tools_inherited(self, workspace: &str) -> String {
        choose!(
            self,
            format!("Dal workspace «{workspace}»"),
            format!("From workspace \"{workspace}\"")
        )
    }

    pub fn tools_palette_run(self, name: &str) -> String {
        choose!(self, format!("Esegui: {name}"), format!("Run: {name}"))
    }

    pub fn tools_palette_run_all(self, name: &str) -> String {
        choose!(
            self,
            format!("Esegui su tutti: {name}…"),
            format!("Run on all: {name}…")
        )
    }

    pub fn tools_status_running(self, name: &str) -> String {
        choose!(self, format!("{name} in corso…"), format!("{name} running…"))
    }

    pub fn tools_done(self, name: &str) -> String {
        choose!(self, format!("{name}: completato"), format!("{name}: completed"))
    }

    pub fn tools_failed(self, name: &str) -> String {
        choose!(self, format!("{name}: non riuscito"), format!("{name}: failed"))
    }

    pub fn tools_quit_running(self, name: &str, repo: &str) -> String {
        choose!(
            self,
            format!("«{name}» in corso in {repo}: verrà interrotto"),
            format!("\"{name}\" running in {repo}: it will be stopped")
        )
    }

    /// Variabili impostate per un'operazione di massa: `Variabili: JAVA_HOME, PATH`.
    pub fn tools_repo_overrides(self, name: &str, repos: usize) -> String {
        choose!(
            self,
            format!("«{name}»: {repos} repo eseguono un loro comando con lo stesso nome"),
            format!("\"{name}\": {repos} repos run their own command with the same name")
        )
    }

    pub fn tools_env_applied(self, names: &str) -> String {
        choose!(
            self,
            format!("Variabili d'ambiente impostate: {names}"),
            format!("Environment variables set: {names}")
        )
    }
}
