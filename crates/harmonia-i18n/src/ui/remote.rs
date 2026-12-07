//! Remote del repository: aggiunta, rinomina, URL, rimozione, fetch del singolo remote.

use std::fmt::Display;

use crate::{Tr, choose, strings};

strings! {
    remote_add => "Aggiungi remote…", "Add remote…";
    remote_add_title => "Aggiungi remote", "Add remote";
    remote_name => "Nome", "Name";
    remote_url => "URL", "URL";
    remote_url_hint => "git@github.com:utente/progetto.git o https://…", "git@github.com:user/project.git or https://…";
    remote_fetch_after => "Fetch dopo l'aggiunta", "Fetch after adding";
    remote_invalid_name => "Nome non valido (spazi, `/`, `..`, `~^:?*[\\`…)", "Invalid name (spaces, `/`, `..`, `~^:?*[\\`…)";
    remote_exists => "Esiste già un remote con questo nome", "A remote with this name already exists";
    remote_fetch => "Fetch di questo remote", "Fetch this remote";
    remote_edit_url => "Modifica URL…", "Edit URL…";
    remote_push_url => "URL di push (facoltativo)", "Push URL (optional)";
    remote_push_url_hint => "vuoto = uguale all'URL di fetch", "empty = same as the fetch URL";
    remote_remove => "Rimuovi…", "Remove…";
    remote_remove_warning => "Spariscono anche i branch remoti di questo remote; i branch locali che lo seguivano restano, ma senza upstream.", "Its remote branches disappear too; local branches tracking it stay, but without an upstream.";
    remote_checkout => "Checkout (crea branch locale)…", "Checkout (create local branch)…";
    remote_checkout_local_name => "Nome del branch locale", "Local branch name";
    remote_checkout_exists => "Esiste già un branch locale con questo nome", "A local branch with this name already exists";
    remote_save => "Salva", "Save";
}

impl Tr {
    pub fn remote_rename_title(self, name: &str) -> String {
        choose!(
            self,
            format!("Rinomina il remote {name}"),
            format!("Rename remote {name}")
        )
    }

    pub fn remote_url_title(self, name: &str) -> String {
        choose!(
            self,
            format!("URL del remote {name}"),
            format!("URL of remote {name}")
        )
    }

    pub fn remote_remove_confirm(self, name: &str) -> String {
        choose!(
            self,
            format!("Rimuovere il remote «{name}»?"),
            format!("Remove the remote “{name}”?")
        )
    }

    pub fn remote_add_label(self, name: &str) -> String {
        choose!(
            self,
            format!("Aggiunta del remote {name}"),
            format!("Adding remote {name}")
        )
    }

    pub fn remote_remove_label(self, name: &str) -> String {
        choose!(
            self,
            format!("Rimozione del remote {name}"),
            format!("Removing remote {name}")
        )
    }

    pub fn remote_checkout_title(self, remote_branch: &str) -> String {
        choose!(
            self,
            format!("Checkout di {remote_branch}"),
            format!("Checkout {remote_branch}")
        )
    }

    pub fn remote_fetch_label(self, name: &str) -> String {
        format!("Fetch {name}")
    }

    pub fn remote_added_fetched(self, summary: impl Display) -> String {
        choose!(
            self,
            format!("remote aggiunto; fetch: {summary}"),
            format!("remote added; fetch: {summary}")
        )
    }
}
