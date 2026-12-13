//! Voci di menu per aprire un file del repository con l'applicazione di sistema o mostrarlo nella sua cartella.

use std::path::{Path, PathBuf};
use std::process::Command;

use harmonia_core::repo::GitPath;
use harmonia_i18n::tr;

/// Percorso sul disco di un file del repository (`GitPath` usa sempre `/`; qui i separatori del sistema).
pub fn on_disk(work_dir: &Path, path: &GitPath) -> PathBuf {
    let mut out = work_dir.to_path_buf();
    out.extend(path.display().split('/').filter(|c| !c.is_empty()));
    out
}

/// Mostra `path` selezionato nel file manager; se non esiste più apre la cartella che lo conteneva.
pub fn reveal(path: &Path) {
    // Con i separatori del sistema: Esplora file non accetta `/`.
    let path: &Path = &path.components().collect::<PathBuf>();
    if !path.exists() {
        crate::open_in_file_manager(path.parent().unwrap_or(path));
        return;
    }
    let result = if cfg!(windows) {
        explorer_select(path)
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(path).spawn()
    } else {
        // Non c'è un modo standard per selezionare il file: si apre la sua cartella.
        let dir = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(dir).spawn()
    };
    if let Err(error) = result {
        crate::report_open_failure(path, &error);
    }
}

/// `explorer /select,"percorso"`: Esplora file vuole le virgolette attaccate a `/select,`, che l'escaping normale
/// degli argomenti non produce.
#[cfg(windows)]
fn explorer_select(path: &Path) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
}

#[cfg(not(windows))]
fn explorer_select(path: &Path) -> std::io::Result<std::process::Child> {
    Command::new("explorer").arg(path).spawn()
}

/// Aggiunge "Apri file" e "Mostra nella cartella" a un menu contestuale. Controlla sul disco solo a menu aperto.
pub fn items(ui: &mut egui::Ui, work_dir: Option<&Path>, path: &GitPath) {
    let Some(work_dir) = work_dir else { return };
    let full = on_disk(work_dir, path);
    let exists = full.exists();
    let parent_exists = full.parent().is_some_and(Path::exists);
    // Una cartella non tracciata compare nello stato come una voce sola.
    let open = if full.is_dir() {
        tr().file_open_folder()
    } else {
        tr().file_open()
    };
    if ui
        .add_enabled(exists, egui::Button::new(open))
        .on_disabled_hover_text(tr().file_missing())
        .clicked()
    {
        crate::open_in_file_manager(&full);
        ui.close();
    }
    if ui
        .add_enabled(exists || parent_exists, egui::Button::new(tr().file_reveal()))
        .on_disabled_hover_text(tr().file_missing())
        .clicked()
    {
        reveal(&full);
        ui.close();
    }
}
