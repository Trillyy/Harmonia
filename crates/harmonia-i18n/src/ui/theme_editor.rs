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
    te_tab_terminal => "Terminale", "Terminal";
    te_tab_text => "Testo", "Text";
    te_tab_contrast => "Contrasto", "Contrast";
    te_save_and_use => "Salva e usa", "Save and use";
    te_discard_changes => "Annulla modifiche", "Discard changes";
    te_unsaved => "Il tema ha modifiche non salvate: chiudendo l'editor si perdono.", "The theme has unsaved changes: closing the editor loses them.";
    te_invalid_color => "Colore non valido: la modifica non viene applicata", "Invalid color: the change is not applied";
    te_covers_theme => "L'editor dei temi è aperto e mostra la sua anteprima: la scelta si vedrà quando lo chiudi.", "The theme editor is open and shows its preview: your choice will be visible once you close it.";
    te_close_without_saving => "Chiudi senza salvare", "Close without saving";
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
    te_control_radius => "Angoli di pulsanti e campi", "Button and field corners";
    te_radius => "Angoli di righe e riquadri", "Row and box corners";
    te_window_radius => "Angoli di finestre e menu", "Window and menu corners";
    te_fonts_note => "Nelle impostazioni di Aspetto è scelto un font personale, che ha la precedenza su quelli del tema: per vedere questi scegli «Dal tema».", "A personal font is chosen in the Appearance settings and takes precedence over the theme's: choose \"From theme\" to see these.";
    te_density_note => "Nelle impostazioni di Aspetto è scelta una densità personale, che ha la precedenza su quella del tema: per vedere questa scegli «Dal tema».", "A personal density is chosen in the Appearance settings and takes precedence over the theme's: choose \"From theme\" to see this one.";
    te_font_default => "Integrato", "Built-in";
    theme_missing_name => "manca `[meta] name`", "`[meta] name` is missing";
    theme_not_a_color => "deve essere una stringa colore", "must be a color string";
    theme_a_string => "una stringa", "a string";
    theme_a_boolean => "true o false", "true or false";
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

/// Errori e avvisi nella lettura dei temi (`harmonia-theme`), mostrati nell'editor.
impl Tr {
    pub fn theme_bad_toml(self, e: impl Display) -> String {
        choose!(
            self,
            format!("TOML non valido: {e}"),
            format!("Invalid TOML: {e}")
        )
    }

    pub fn theme_bad_toml_ignored(self, e: impl Display) -> String {
        choose!(
            self,
            format!("TOML non valido, tema ignorato: {e}"),
            format!("Invalid TOML, theme ignored: {e}")
        )
    }

    pub fn theme_palette_cycle(self, name: &str) -> String {
        choose!(
            self,
            format!("riferimenti di palette troppo annidati (ciclo?) su `${name}`"),
            format!("palette references nested too deeply (cycle?) at `${name}`")
        )
    }

    pub fn theme_palette_undefined(self, name: &str) -> String {
        choose!(
            self,
            format!("colore di palette `${name}` non definito"),
            format!("palette color `${name}` is not defined")
        )
    }

    pub fn theme_palette_not_string(self, name: &str) -> String {
        choose!(
            self,
            format!("palette.{name} deve essere una stringa"),
            format!("palette.{name} must be a string")
        )
    }

    pub fn theme_bad_color(self, text: &str) -> String {
        choose!(
            self,
            format!("`{text}` non è un colore valido (#rgb, #rrggbb, #rrggbbaa)"),
            format!("`{text}` is not a valid color (#rgb, #rrggbb, #rrggbbaa)")
        )
    }

    pub fn theme_using_inherited(self, token: &str, e: &str) -> String {
        choose!(
            self,
            format!("{token}: {e}; uso il valore ereditato"),
            format!("{token}: {e}; using the inherited value")
        )
    }

    pub fn theme_token_missing(self, token: &str) -> String {
        choose!(
            self,
            format!("{token}: token mancante anche nel tema base"),
            format!("{token}: token missing even from the base theme")
        )
    }

    pub fn theme_not_a_color_list(self, token: &str) -> String {
        choose!(
            self,
            format!("{token}: deve essere una lista di colori"),
            format!("{token}: must be a list of colors")
        )
    }

    pub fn theme_list_empty(self, token: &str) -> String {
        choose!(
            self,
            format!("{token}: lista mancante o vuota"),
            format!("{token}: list missing or empty")
        )
    }

    pub fn theme_expected(self, token: &str, expected: &str) -> String {
        choose!(
            self,
            format!("{token}: atteso {expected}; uso il valore ereditato"),
            format!("{token}: expected {expected}; using the inherited value")
        )
    }

    pub fn theme_a_number(self, lo: f32, hi: f32) -> String {
        choose!(
            self,
            format!("un numero tra {lo} e {hi}"),
            format!("a number between {lo} and {hi}")
        )
    }

    pub fn theme_unknown_section(self, section: &str) -> String {
        choose!(
            self,
            format!("sezione sconosciuta `[{section}]`"),
            format!("unknown section `[{section}]`")
        )
    }

    pub fn theme_not_a_section(self, section: &str) -> String {
        choose!(
            self,
            format!("`{section}` deve essere una sezione `[{section}]`"),
            format!("`{section}` must be a `[{section}]` section")
        )
    }

    pub fn theme_unknown_key(self, section: &str, key: &str) -> String {
        choose!(
            self,
            format!("chiave sconosciuta `{section}.{key}`"),
            format!("unknown key `{section}.{key}`")
        )
    }

    pub fn theme_bad_kind(self, kind: &str) -> String {
        choose!(
            self,
            format!("meta.kind `{kind}` non valido (dark | light)"),
            format!("invalid meta.kind `{kind}` (dark | light)")
        )
    }

    pub fn theme_folder_unreadable(self, e: impl Display) -> String {
        choose!(
            self,
            format!("cartella dei temi illeggibile: {e}"),
            format!("cannot read the themes folder: {e}")
        )
    }

    pub fn theme_builtin_id(self, id: &str) -> String {
        choose!(
            self,
            format!("`{id}` è l'id di un tema integrato: rinomina il file per personalizzarlo"),
            format!("`{id}` is the id of a built-in theme: rename the file to customize it")
        )
    }

    pub fn theme_file_unreadable(self, e: impl Display) -> String {
        choose!(
            self,
            format!("file illeggibile: {e}"),
            format!("cannot read the file: {e}")
        )
    }

    pub fn theme_extends_cycle(self, id: &str) -> String {
        choose!(
            self,
            format!("ciclo in `extends` su `{id}`"),
            format!("cycle in `extends` at `{id}`")
        )
    }

    pub fn theme_parent_missing(self, parent: &str) -> String {
        choose!(
            self,
            format!("`extends = \"{parent}\"`: tema non trovato, uso il tema base"),
            format!("`extends = \"{parent}\"`: theme not found, using the base theme")
        )
    }

    pub fn theme_missing(self, fallback: &str) -> String {
        choose!(
            self,
            format!("tema non trovato, uso `{fallback}`"),
            format!("theme not found, using `{fallback}`")
        )
    }

    pub fn theme_kind_missing(self, kind: &str) -> String {
        choose!(
            self,
            format!("`meta.kind` assente nella catena, assumo `{kind}`"),
            format!("`meta.kind` missing from the chain, assuming `{kind}`")
        )
    }

    pub fn theme_contrast_pair(self, text: &str, background: &str) -> String {
        choose!(
            self,
            format!("{text} su {background}"),
            format!("{text} on {background}")
        )
    }
}
