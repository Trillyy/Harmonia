//! Barra dei menu e finestre aperte da lì (apri, clona, nuovo tag, informazioni).

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    menu_file => "File", "File";
    menu_edit => "Modifica", "Edit";
    menu_view => "Visualizza", "View";
    menu_repository => "Repository", "Repository";
    menu_workspace => "Workspace", "Workspace";
    menu_help => "Aiuto", "Help";

    menu_new_workspace => "Nuovo workspace…", "New workspace…";
    menu_open_repo => "Apri repository…", "Open repository…";
    menu_clone_repo => "Clona repository…", "Clone repository…";
    menu_import_manifest => "Importa da manifest…", "Import from manifest…";
    menu_quit => "Esci", "Quit";
    menu_settings => "Impostazioni…", "Settings…";
    menu_mode => "Modalità", "Mode";
    menu_zoom_in => "Ingrandisci", "Zoom in";
    menu_zoom_out => "Riduci", "Zoom out";
    menu_zoom_reset => "Dimensione reale", "Actual size";
    menu_sidebar => "Barra laterale", "Sidebar";
    menu_new_branch => "Nuovo branch…", "New branch…";
    menu_new_tag => "Nuovo tag…", "New tag…";
    menu_open_folder => "Apri nella cartella", "Show in folder";
    menu_open_terminal => "Apri terminale", "Open terminal";
    menu_bulk => "Operazioni di massa", "Bulk operations";
    menu_open_logs => "Apri la cartella dei log", "Open the logs folder";
    menu_about => "Informazioni su Harmonia", "About Harmonia";

    open_repo_title => "Apri repository", "Open repository";
    open_repo_path => "Cartella del repository", "Repository folder";
    clone_title => "Clona repository", "Clone repository";
    clone_url => "URL (HTTPS o SSH)", "URL (HTTPS or SSH)";
    clone_parent => "Cartella in cui clonare", "Folder to clone into";
    clone_button => "Clona", "Clone";
    tag_title => "Nuovo tag", "New tag";
    tag_message => "Messaggio (facoltativo: con messaggio il tag è annotato)", "Message (optional: with a message the tag is annotated)";
    tag_push => "Pubblica il tag sul remote", "Push the tag to the remote";
    about_text => "Client Git desktop multi-repository.", "Multi-repository desktop Git client.";
    about_license => "Licenza MIT", "MIT License";
}

impl Tr {
    pub fn clone_into(self, path: impl Display) -> String {
        choose!(
            self,
            format!("Verrà creato: {path}"),
            format!("Will be created: {path}")
        )
    }

    pub fn clone_of(self, name: &str) -> String {
        choose!(self, format!("Clone di {name}"), format!("Cloning {name}"))
    }

    pub fn tag_label(self, name: &str) -> String {
        format!("Tag {name}")
    }

    pub fn about_version(self, version: &str) -> String {
        choose!(self, format!("Versione {version}"), format!("Version {version}"))
    }
}
