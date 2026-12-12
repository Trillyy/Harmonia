//! Aggiornamenti dell'app: finestra, barra di stato, impostazioni.

use crate::{Tr, choose, strings};

strings! {
    menu_check_updates => "Cerca aggiornamenti…", "Check for updates…";
    update_title => "Aggiornamenti", "Updates";
    update_checking => "Ricerca di aggiornamenti…", "Checking for updates…";
    update_failed => "Impossibile cercare gli aggiornamenti.", "Could not check for updates.";
    update_retry => "Riprova", "Retry";
    update_notes => "Novità", "What's new";
    update_install => "Scarica e installa", "Download and install";
    update_open_page => "Apri la pagina della release", "Open the release page";
    update_manual_note => "Questa installazione non si aggiorna da sola (pacchetto .deb o MSI, oppure compilata dai sorgenti): scarica la nuova versione dalla pagina della release.", "This installation does not update itself (.deb or MSI package, or built from source): download the new version from the release page.";
    update_skip => "Salta questa versione", "Skip this version";
    update_later => "Più tardi", "Later";
    update_downloading => "Download dell'aggiornamento…", "Downloading the update…";
    update_ready => "Aggiornamento scaricato e verificato. Harmonia si chiuderà per installarlo e si riaprirà da sola.", "Update downloaded and verified. Harmonia will close to install it and reopen by itself.";
    update_restart => "Riavvia e aggiorna", "Restart and update";
    update_install_failed => "Installazione dell'aggiornamento non riuscita.", "Could not install the update.";
    update_download_failed => "Download dell'aggiornamento non riuscito.", "Could not download the update.";
    update_not_configured => "Questa build non può verificare gli aggiornamenti (manca la chiave pubblica).", "This build cannot verify updates (the public key is missing).";
    update_status_ready => "Riavvia per aggiornare", "Restart to update";

    set_updates => "Aggiornamenti", "Updates";
    set_updates_auto => "Cerca aggiornamenti all'avvio", "Check for updates on startup";
    set_updates_help => "Al più una volta al giorno, dalle release di Harmonia su GitHub: la richiesta comunica a GitHub il tuo indirizzo IP e la versione in uso.", "At most once a day, from Harmonia's releases on GitHub: the request tells GitHub your IP address and the version in use.";
    set_updates_now => "Cerca ora", "Check now";
}

impl Tr {
    pub fn update_relaunch_failed(self, error: &str) -> String {
        choose!(
            self,
            format!("riavvio non riuscito: {error}"),
            format!("restart failed: {error}")
        )
    }

    pub fn update_bad_endpoint(self, error: &str) -> String {
        choose!(
            self,
            format!("indirizzo degli aggiornamenti non valido: {error}"),
            format!("invalid update address: {error}")
        )
    }

    pub fn update_up_to_date(self, version: &str) -> String {
        choose!(
            self,
            format!("Harmonia {version} è la versione più recente."),
            format!("Harmonia {version} is the latest version.")
        )
    }

    pub fn update_available(self, version: &str, current: &str) -> String {
        choose!(
            self,
            format!("È disponibile Harmonia {version} (in uso: {current})."),
            format!("Harmonia {version} is available (current: {current}).")
        )
    }

    pub fn update_published(self, date: &str) -> String {
        choose!(
            self,
            format!("Pubblicata il {date}"),
            format!("Released on {date}")
        )
    }

    /// Voce della barra di stato e titolo della notifica.
    pub fn update_status_available(self, version: &str) -> String {
        choose!(
            self,
            format!("Aggiornamento {version} disponibile"),
            format!("Update {version} available")
        )
    }

    pub fn update_toast_detail(self) -> &'static str {
        self.pick(
            "Clicca sulla voce nella barra di stato per i dettagli.",
            "Click the entry in the status bar for details.",
        )
    }

    pub fn update_status_downloading(self, percent: Option<u64>) -> String {
        match percent {
            Some(p) => choose!(
                self,
                format!("Download aggiornamento {p}%"),
                format!("Downloading update {p}%")
            ),
            None => self.update_downloading().to_owned(),
        }
    }
}
