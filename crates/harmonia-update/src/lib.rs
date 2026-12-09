//! Aggiornamento automatico di Harmonia.
//!
//! Il controllo legge `latest.json` dall'ultima release pubblicata su GitHub (le release in bozza non contano:
//! un aggiornamento arriva agli utenti solo quando la release viene pubblicata). Il pacchetto scaricato si
//! installa solo se la sua firma minisign corrisponde alla chiave pubblica compilata nell'app
//! (`updater.pub`, generata con `cargo packager signer generate`: vedi `docs/packaging.md`).
//!
//! Tutte le funzioni fanno rete o I/O: vanno chiamate fuori dal thread dell'interfaccia, tranne
//! [`Downloaded::install`], che scrive il pacchetto già in memoria e lancia l'installer.

use std::path::PathBuf;
use std::time::Duration;

use cargo_packager_updater::{Config, UpdaterBuilder, WindowsConfig, WindowsUpdateInstallMode};

/// Manifest dell'ultima release pubblicata.
pub const ENDPOINT: &str = "https://github.com/Trillyy/Harmonia/releases/latest/download/latest.json";
/// Pagina dell'ultima release: da qui si scarica a mano quando l'installazione non si aggiorna da sola.
pub const RELEASES_PAGE: &str = "https://github.com/Trillyy/Harmonia/releases/latest";
/// Sostituisce [`ENDPOINT`] (prove con un `latest.json` servito in locale).
pub const ENDPOINT_ENV: &str = "HARMONIA_UPDATE_ENDPOINT";

/// Chiave pubblica minisign (base64, contenuto del file `.pub`). Vuota = aggiornamenti disattivati.
const PUBKEY: &str = include_str!("../updater.pub");
const TIMEOUT: Duration = Duration::from_secs(30);

/// Versione di questa build.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// `true` se la build ha una chiave pubblica e quindi può verificare gli aggiornamenti.
pub fn is_configured() -> bool {
    !PUBKEY.trim().is_empty()
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("questa build non ha la chiave pubblica degli aggiornamenti")]
    NotConfigured,
    #[error("indirizzo degli aggiornamenti non valido: {0}")]
    Endpoint(String),
    #[error(transparent)]
    Updater(#[from] cargo_packager_updater::Error),
}

/// Come si aggiorna questa installazione.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Installer NSIS (Windows), bundle `.app` (macOS), AppImage (Linux): scarica e installa da sola.
    SelfUpdate,
    /// MSI, `.deb`, build dai sorgenti: si avvisa e si rimanda alla pagina della release.
    Manual,
}

/// Riconosce il pacchetto da cui è stata installata l'app in esecuzione.
pub fn install_kind() -> InstallKind {
    let exe = std::env::current_exe().ok();
    let self_update = if cfg!(windows) {
        // Solo l'installer NSIS lascia `uninstall.exe` accanto all'eseguibile; l'MSI no.
        exe.as_deref()
            .and_then(std::path::Path::parent)
            .is_some_and(|dir| dir.join("uninstall.exe").is_file())
    } else if cfg!(target_os = "macos") {
        exe.is_some_and(|p| p.to_string_lossy().contains(".app/Contents/MacOS"))
    } else {
        std::env::var_os("APPIMAGE").is_some()
    };
    if self_update {
        InstallKind::SelfUpdate
    } else {
        InstallKind::Manual
    }
}

/// Una versione più recente pubblicata.
#[derive(Debug, Clone)]
pub struct Available {
    pub version: String,
    /// Note di rilascio (Markdown).
    pub notes: Option<String>,
    /// Data di pubblicazione, `AAAA-MM-GG`.
    pub date: Option<String>,
    update: cargo_packager_updater::Update,
}

/// Cerca una versione più recente di quella in esecuzione. `Ok(None)`: nessuna, oppure nessuna release
/// pubblicata o nessun pacchetto per questa piattaforma.
pub fn check() -> Result<Option<Available>, UpdateError> {
    if !is_configured() {
        return Err(UpdateError::NotConfigured);
    }
    let endpoint = std::env::var(ENDPOINT_ENV).unwrap_or_else(|_| ENDPOINT.to_owned());
    let url = endpoint
        .parse()
        .map_err(|_| UpdateError::Endpoint(endpoint.clone()))?;
    let version = current_version()
        .parse()
        .map_err(|_| UpdateError::Endpoint(current_version().to_owned()))?;
    let config = Config {
        endpoints: vec![url],
        pubkey: PUBKEY.trim().to_owned(),
        windows: Some(WindowsConfig {
            // Finestra con la sola barra di avanzamento; `/R` (aggiunto dalla modalità) riapre l'app alla fine,
            // `/NS` non ricrea i collegamenti che l'utente avesse tolto.
            install_mode: Some(WindowsUpdateInstallMode::Passive),
            installer_args: Some(vec!["/NS".to_owned()]),
        }),
    };
    let updater = UpdaterBuilder::new(version, config)
        .timeout(TIMEOUT)
        .header("User-Agent", format!("Harmonia/{}", current_version()))?
        .build()?;
    match updater.check() {
        Ok(found) => Ok(found.map(|update| Available {
            version: update.version.clone(),
            notes: update
                .body
                .clone()
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty()),
            date: update
                .date
                .map(|d| format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())),
            update,
        })),
        // 404 del manifest (nessuna release pubblicata) o piattaforma assente dal manifest.
        Err(
            error @ (cargo_packager_updater::Error::ReleaseNotFound
            | cargo_packager_updater::Error::TargetNotFound(_)),
        ) => {
            tracing::info!(%error, "nessun aggiornamento disponibile per questa piattaforma");
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

impl Available {
    /// Scarica il pacchetto e ne verifica la firma. `progress(scaricati, totale)` è chiamata a ogni blocco.
    pub fn download(&self, progress: impl Fn(u64, Option<u64>)) -> Result<Downloaded, UpdateError> {
        let done = std::cell::Cell::new(0_u64);
        let bytes = self.update.download_extended(
            |chunk, total| {
                done.set(done.get() + chunk as u64);
                progress(done.get(), total);
            },
            || {},
        )?;
        Ok(Downloaded {
            update: self.update.clone(),
            bytes,
        })
    }
}

/// Pacchetto scaricato e verificato, pronto da installare.
pub struct Downloaded {
    update: cargo_packager_updater::Update,
    bytes: Vec<u8>,
}

impl std::fmt::Debug for Downloaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Downloaded")
            .field("version", &self.update.version)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl Downloaded {
    pub fn version(&self) -> &str {
        &self.update.version
    }

    /// Installa l'aggiornamento. Prima di chiamarla l'app deve aver salvato tutto il suo stato.
    ///
    /// - **Windows**: lancia l'installer NSIS e **termina subito il processo** (`exit(0)`, senza distruttori);
    ///   l'installer riapre Harmonia alla fine.
    /// - **macOS / Linux**: sostituisce il bundle o l'AppImage e ritorna; l'app va riaperta con [`relaunch`] e
    ///   chiusa.
    pub fn install(self) -> Result<(), UpdateError> {
        tracing::info!(version = %self.update.version, "installazione dell'aggiornamento");
        self.update.install(self.bytes)?;
        Ok(())
    }
}

/// Avvia una nuova istanza dell'app appena aggiornata (macOS, Linux). Il chiamante poi chiude la propria.
pub fn relaunch() -> std::io::Result<()> {
    let exe = std::env::var_os("APPIMAGE")
        .filter(|_| cfg!(target_os = "linux"))
        .map(PathBuf::from)
        .map_or_else(std::env::current_exe, Ok)?;
    std::process::Command::new(exe).spawn().map(drop)
}
