//! Pulsante «Sfoglia…» accanto ai campi percorso: dialogo nativo del sistema (`rfd`).
//!
//! Il dialogo è modale e sincrono: la finestra resta ferma finché è aperto, come in ogni app desktop. Il campo
//! di testo resta modificabile, per incollare un percorso.

use std::path::Path;

use crate::text_menu::TextMenuExt;
use harmonia_i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Folder,
    /// File `harmonia.toml` (o un altro `.toml`).
    Manifest,
}

/// Disegna il pulsante; se l'utente sceglie qualcosa scrive il percorso in `value` e restituisce `true`.
pub fn button(ui: &mut egui::Ui, value: &mut String, pick: Pick) -> bool {
    if !ui.button(tr().browse()).clicked() {
        return false;
    }
    let mut dialog = rfd::FileDialog::new();
    let current = Path::new(value.trim());
    if current.is_dir() {
        dialog = dialog.set_directory(current);
    } else if let Some(parent) = current.parent().filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(parent);
    }
    let chosen = match pick {
        Pick::Folder => dialog.pick_folder(),
        Pick::Manifest => dialog.add_filter("TOML", &["toml"]).pick_file(),
    };
    match chosen {
        Some(path) => {
            *value = path.display().to_string();
            true
        }
        None => false,
    }
}

/// Esito di [`path_row`].
#[derive(Debug, Clone)]
pub struct PathRow {
    /// Il campo di testo, per metterci il cursore all'apertura della finestra.
    pub field: egui::Response,
    /// Percorso cambiato (scritto o scelto con «Sfoglia…»).
    pub changed: bool,
    /// Invio premuto nel campo: conferma la finestra.
    pub submitted: bool,
}

/// Riga "campo + Sfoglia…".
pub fn path_row(ui: &mut egui::Ui, value: &mut String, hint: &str, pick: Pick, width: f32) -> PathRow {
    ui.horizontal(|ui| {
        let field = ui
            .add(
                egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .desired_width(width - 90.0),
            )
            .text_menu();
        let submitted = crate::text_menu::submitted(&field);
        PathRow {
            changed: button(ui, value, pick) || field.changed(),
            submitted,
            field,
        }
    })
    .inner
}
