//! Conteggi, scorciatoie, command palette, file history/blame, font, anteprima del tema.

use std::fmt::Display;

use crate::{Tr, choose, strings};

/// Conteggi con singolare e plurale: `n_commits(3)` → "3 commit".
macro_rules! counts {
    ($( $name:ident => ($it1:literal, $itn:literal), ($en1:literal, $enn:literal); )*) => {
        impl Tr {
            $(
                pub fn $name(self, n: usize) -> String {
                    choose!(self, self.count(n, $it1, $itn), self.count(n, $en1, $enn))
                }
            )*
        }
    };
}

counts! {
    n_commits => ("commit", "commit"), ("commit", "commits");
    n_repos => ("repo", "repo"), ("repo", "repos");
    n_changes => ("modifica", "modifiche"), ("change", "changes");
    n_conflicts => ("conflitto", "conflitti"), ("conflict", "conflicts");
    n_errors => ("errore", "errori"), ("error", "errors");
    n_results => ("risultato", "risultati"), ("result", "results");
    n_files => ("file", "file"), ("file", "files");
    n_items => ("elemento", "elementi"), ("item", "items");
    n_hunks => ("blocco", "blocchi"), ("hunk", "hunks");
    n_changed_lines => ("riga modificata", "righe modificate"), ("changed line", "changed lines");
    n_selected_repos => ("repo selezionato", "repo selezionati"), ("repo selected", "repos selected");
    n_staged_files => ("file in stage", "file in stage"), ("staged file", "staged files");
    n_files_to_stage => ("file da mettere in stage", "file da mettere in stage"), ("file to stage", "files to stage");
    n_repos_run => ("repo eseguito", "repo eseguiti"), ("repo will run", "repos will run");
    n_pages => ("pagina", "pagine"), ("page", "pages");
    n_glyphs => ("glifo", "glifi"), ("glyph", "glyphs");
    n_fonts => ("font nel file", "font nel file"), ("font in the file", "fonts in the file");
    n_channels => ("canale", "canali"), ("channel", "channels");
    n_skipped => ("saltato", "saltati"), ("skipped", "skipped");
}

strings! {
    // Menu contestuale dei campi di testo
    text_cut => "Taglia", "Cut";
    text_copy => "Copia", "Copy";
    text_paste => "Incolla", "Paste";
    text_select_all => "Seleziona tutto", "Select all";

    // Menu contestuale dei file
    file_open => "Apri file", "Open file";
    file_open_folder => "Apri cartella", "Open folder";
    open_failed => "Impossibile aprire il percorso", "Cannot open the path";
    open_missing => "non esiste più", "it no longer exists";
    file_reveal => "Mostra nella cartella", "Show in folder";
    file_missing => "Il file non c'è nella working copy.", "The file is not in the working copy.";

    // Azioni (scorciatoie e palette)
    action_refresh => "Aggiorna", "Refresh";
    action_commit => "Commit (nella working copy)", "Commit (in the working copy)";
    action_dashboard => "Dashboard del workspace", "Workspace dashboard";
    action_history => "History del repo", "Repository history";
    action_working_copy => "Working copy del repo", "Repository working copy";
    action_search => "Ricerca nel workspace", "Search the workspace";
    action_timeline => "Timeline del workspace", "Workspace timeline";
    action_palette => "Command palette", "Command palette";
    action_settings => "Impostazioni", "Settings";
    action_open_repo => "Apri repository", "Open repository";
    action_undo => "Annulla ultima operazione", "Undo last operation";
    menu_undo => "Annulla ultima operazione…", "Undo last operation…";
    preset_default => "Predefinito (Ctrl+…)", "Default (Ctrl+…)";
    preset_function_keys => "Tasti funzione (F5–F9)", "Function keys (F5–F9)";

    // Finestra delle scorciatoie
    shortcuts_title => "Scorciatoie da tastiera", "Keyboard shortcuts";
    shortcuts_reset_all => "Ripristina tutto", "Reset all";
    shortcuts_reset_all_hint => "Togli le modifiche: valgono solo le scorciatoie del preset", "Remove your changes: only the preset shortcuts apply";
    shortcuts_capturing => "premi una combinazione… (Esc annulla)", "press a key combination… (Esc cancels)";
    shortcuts_needs_modifier => "serve Ctrl o Alt, oppure un tasto funzione (Esc annulla)", "use Ctrl or Alt, or a function key (Esc cancels)";
    shortcuts_clipboard => "riservata a copia, taglia e incolla (Esc annulla)", "reserved for copy, cut and paste (Esc cancels)";
    shortcuts_change => "Cambia", "Change";
    shortcuts_none => "Nessuna", "None";
    shortcuts_preset => "Preset", "Preset";
    shortcuts_back_to_preset =>"Torna alla scorciatoia del preset", "Back to the preset shortcut";
    shortcuts_footer => "Ctrl corrisponde a Cmd su macOS. Le modifiche si salvano subito.", "Ctrl means Cmd on macOS. Changes are saved immediately.";

    // Command palette
    palette_hint => "Cerca un comando, un repo, un tema…", "Search for a command, a repo, a theme…";
    palette_no_results => "Nessun comando trovato", "No matching commands";
    palette_bulk => "Bulk", "Bulk";
    palette_workspace => "Workspace", "Workspace";
    palette_repo => "Repo", "Repo";
    palette_theme => "Tema", "Theme";
    palette_light => "chiaro", "light";
    palette_dark => "scuro", "dark";
    palette_open_themes_folder => "Apri cartella temi", "Open themes folder";
    palette_open_fonts_folder => "Apri cartella font", "Open fonts folder";
    palette_shortcuts => "Scorciatoie da tastiera…", "Keyboard shortcuts…";
    palette_theme_editor => "Editor dei temi…", "Theme editor…";

    // History e blame di un file
    file_not_in_commit => "il file non compare tra le modifiche del commit (merge?)", "the file is not among the commit's changes (merge?)";
    file_loading_history => "Lettura della history del file…", "Reading the file history…";
    file_select_commit => "Seleziona un commit per vedere come ha cambiato il file", "Select a commit to see how it changed the file";
    file_computing_blame => "Calcolo del blame…", "Computing the blame…";

    theme_preview_title => "Anteprima del tema", "Theme preview";
}

impl Tr {
    pub fn shortcuts_conflict(self, keys: &str, actions: &str) -> String {
        choose!(
            self,
            format!("{keys} è assegnata a più azioni: {actions} (vale solo la prima)"),
            format!("{keys} is assigned to several actions: {actions} (only the first one applies)")
        )
    }

    pub fn file_path_in_commit(self, path: impl Display) -> String {
        choose!(
            self,
            format!("\n(in questo commit: {path})"),
            format!("\n(in this commit: {path})")
        )
    }

    pub fn font_not_found(self, name: &str, dir: impl Display) -> String {
        choose!(
            self,
            format!("font «{name}» non trovato in {dir}"),
            format!("font «{name}» not found in {dir}")
        )
    }

    pub fn font_error(self, name: &str, e: impl Display) -> String {
        format!("font «{name}»: {e}")
    }

    pub fn font_not_truetype(self, name: &str) -> String {
        choose!(
            self,
            format!("font «{name}»: file non riconosciuto come TrueType/OpenType"),
            format!("font «{name}»: not a TrueType/OpenType file")
        )
    }
}
