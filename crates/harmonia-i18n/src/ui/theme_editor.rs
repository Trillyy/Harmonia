//! Editor dei temi.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    te_title => "Editor dei temi", "Theme editor";
    te_theme => "Tema", "Theme";
    te_save_or_cancel_first => "Salva o annulla le modifiche prima di cambiare tema", "Save or discard your changes before switching theme";
    te_duplicate => "Duplica", "Duplicate";
    te_duplicate_hint => "Nuovo tema utente che eredita da questo", "New user theme inheriting from this one";
    te_save_or_cancel => "Salva o annulla le modifiche prima", "Save or discard your changes first";
    te_duplicated => "Duplicato: modifica e salva per crearlo", "Duplicated: edit and save to create it";
    te_import_menu => "Importa…", "Import…";
    te_import_hint => "Incolla il TOML di un tema", "Paste a theme's TOML";
    te_export => "Esporta", "Export";
    te_export_hint => "Copia il TOML del tema negli appunti", "Copy the theme's TOML to the clipboard";
    te_export_builtin => "I temi integrati sono già inclusi in Harmonia: duplicali per esportarli", "Built-in themes are already included in Harmonia: duplicate them to export";
    te_copied => "TOML copiato negli appunti", "TOML copied to the clipboard";
    te_paste_here => "Incolla qui il TOML del tema", "Paste the theme's TOML here";
    te_import => "Importa", "Import";
    te_imported => "Importato: controlla l'anteprima e salva", "Imported: check the preview and save";
    te_builtin_readonly => "Tema integrato: non modificabile. Usa «Duplica» per crearne una versione tua.", "Built-in theme: read-only. Use «Duplicate» to make your own version.";
    te_name => "Nome", "Name";
    te_tab_ui => "Interfaccia", "Interface";
    te_tab_status_refs => "Stato e ref", "Status and refs";
    te_tab_graph => "Grafo", "Graph";
    te_tab_text => "Testo", "Text";
    te_tab_contrast => "Contrasto", "Contrast";
    te_save_and_use => "Salva e usa", "Save and use";
    te_discard_changes => "Annulla modifiche", "Discard changes";
    te_confirm_delete => "Conferma eliminazione", "Confirm deletion";
    te_delete => "Elimina…", "Delete…";
    te_palette_help => "Colori di base: i token che li usano ($nome) cambiano insieme.", "Base colors: tokens that use them ($name) change together.";
    te_inherit => "eredita", "inherit";
    te_inherit_hint => "Togli la modifica: torna al valore ereditato", "Remove the change: go back to the inherited value";
    te_lanes_help => "lanes — colori delle linee del grafo, separati da virgole", "lanes — graph line colors, comma-separated";
    te_syntax_help => "colori del codice nei diff", "code colors in diffs";
    te_text_size => "Dimensione del testo", "Text size";
    te_line_height => "Interlinea", "Line height";
    te_density => "Densità", "Density";
    te_fonts_note => "Nelle impostazioni di Aspetto è scelto un font personale, che ha la precedenza su quelli del tema: per vedere questi scegli «Dal tema».", "A personal font is chosen in the Appearance settings and takes precedence over the theme's: choose \"From theme\" to see these.";
    te_density_note => "Nelle impostazioni di Aspetto è scelta una densità personale, che ha la precedenza su quella del tema: per vedere questa scegli «Dal tema».", "A personal density is chosen in the Appearance settings and takes precedence over the theme's: choose \"From theme\" to see this one.";
    te_font_default => "Integrato", "Built-in";
    te_all_pass => "Tutte le coppie rispettano WCAG AA", "All pairs meet WCAG AA";
}

impl Tr {
    pub fn te_builtin(self, name: &str) -> String {
        choose!(self, format!("{name} (integrato)"), format!("{name} (built-in)"))
    }

    pub fn te_copy_of(self, name: &str) -> String {
        choose!(self, format!("{name} (copia)"), format!("{name} (copy)"))
    }

    pub fn te_import_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("Importazione non riuscita: {e}"),
            format!("Import failed: {e}")
        )
    }

    pub fn te_file(self, id: &str) -> String {
        format!("file: {id}.toml")
    }

    pub fn te_saved_in(self, path: impl Display) -> String {
        choose!(self, format!("Salvato in {path}"), format!("Saved to {path}"))
    }

    pub fn te_save_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("Salvataggio non riuscito: {e}"),
            format!("Save failed: {e}")
        )
    }

    pub fn te_delete_failed(self, e: impl Display) -> String {
        choose!(
            self,
            format!("Eliminazione non riuscita: {e}"),
            format!("Deletion failed: {e}")
        )
    }

    pub fn te_from(self, source: impl Display) -> String {
        choose!(self, format!("da {source}"), format!("from {source}"))
    }

    pub fn te_failing_pairs(self, n: usize) -> String {
        choose!(
            self,
            format!("{n} coppie sotto la soglia WCAG AA"),
            format!("{n} pairs below the WCAG AA threshold")
        )
    }
}
