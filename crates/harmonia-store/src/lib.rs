//! Persistenza di Harmonia: directory dell'app e impostazioni utente.
//!
//! Un file di impostazioni illeggibile o non valido non blocca l'avvio: si usano i default e si registra un warning.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Variabile d'ambiente che sostituisce la config dir (installazioni portable, test).
pub const CONFIG_DIR_ENV: &str = "HARMONIA_CONFIG_DIR";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("impossibile determinare la home directory dell'utente")]
    NoHomeDir,
    #[error("I/O su {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("serializzazione delle impostazioni: {0}")]
    Serialize(#[from] toml::ser::Error),
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Directory usate dall'app.
#[derive(Debug, Clone)]
pub struct AppDirs {
    /// `%APPDATA%\Harmonia\config`, `~/.config/harmonia`, `~/Library/Application Support/Harmonia`.
    pub config: PathBuf,
    /// Log rotanti, nella data dir locale (non sincronizzata dai profili roaming).
    pub logs: PathBuf,
    /// Cache (grafo, indice di ricerca).
    pub cache: PathBuf,
}

impl AppDirs {
    pub fn discover() -> Result<Self, StoreError> {
        if let Some(root) = std::env::var_os(CONFIG_DIR_ENV) {
            let root = PathBuf::from(root);
            return Ok(Self {
                logs: root.join("logs"),
                cache: root.join("cache"),
                config: root,
            });
        }
        let dirs = directories::ProjectDirs::from("", "", "Harmonia").ok_or(StoreError::NoHomeDir)?;
        Ok(Self {
            config: dirs.config_dir().to_path_buf(),
            logs: dirs.data_local_dir().join("logs"),
            cache: dirs.cache_dir().to_path_buf(),
        })
    }

    /// Cartella dei temi utente (`*.toml`).
    pub fn themes(&self) -> PathBuf {
        self.config.join("themes")
    }

    /// Cartella dei font utente (`*.ttf`, `*.otf`): il nome del file senza estensione è il nome del font.
    pub fn fonts(&self) -> PathBuf {
        self.config.join("fonts")
    }

    pub fn workspaces_file(&self) -> PathBuf {
        self.config.join("workspaces.toml")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.toml")
    }

    /// Crea le directory se mancano.
    pub fn ensure(&self) -> Result<(), StoreError> {
        for dir in [
            &self.config,
            &self.themes(),
            &self.fonts(),
            &self.logs,
            &self.cache,
        ] {
            std::fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        Ok(())
    }
}

/// Modalità chiaro/scuro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// Segue l'impostazione del sistema operativo.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub mode: ThemeMode,
    /// Tema usato in modalità chiara (id = nome del file senza estensione, o id di un tema integrato).
    pub light_theme: String,
    /// Tema usato in modalità scura.
    pub dark_theme: String,
    /// Font dell'interfaccia (nome di un file nella cartella `fonts/`). `None` = quello del tema.
    pub ui_font: Option<String>,
    /// Font a spaziatura fissa (codice, diff, SHA). `None` = quello del tema.
    pub mono_font: Option<String>,
    /// Densità (`compact`, `normal`, `comfortable`). `None` = quella del tema.
    pub density: Option<String>,
    pub icons: IconSet,
    /// Lingua dell'interfaccia (`it`, `en`). `None` = quella del sistema.
    pub language: Option<String>,
    /// Ingrandimento dell'interfaccia (1.0 = 100%).
    pub zoom: f32,
}

/// Set di icone dell'interfaccia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IconSet {
    /// Phosphor, tratto sottile.
    #[default]
    Phosphor,
    /// Phosphor, icone piene.
    PhosphorFill,
    /// Nessun font di icone: solo testo e frecce Unicode.
    Symbols,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            mode: ThemeMode::System,
            light_theme: "harmonia-light".into(),
            dark_theme: "harmonia-dark".into(),
            ui_font: None,
            mono_font: None,
            density: None,
            icons: IconSet::default(),
            language: None,
            zoom: 1.0,
        }
    }
}

/// Scorciatoie da tastiera: un preset più le modifiche dell'utente.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutSettings {
    /// `default` o `function-keys`.
    pub preset: String,
    /// Azione → combinazione (`"Ctrl+Shift+F"`); stringa vuota = nessuna scorciatoia.
    pub overrides: BTreeMap<String, String>,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            preset: "default".into(),
            overrides: BTreeMap::new(),
        }
    }
}

/// Dimensioni dei pannelli e colonne visibili, ricordate per workspace.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelLayout {
    /// Dimensione (in punti) per nome: pannelli (`sidebar`, `commit_detail`...) e colonne (`column.branch`...).
    pub sizes: BTreeMap<String, f32>,
    /// Colonne della dashboard nascoste (per chiave: `branch`, `sync`...).
    pub hidden_columns: Vec<String>,
}

/// Esecuzione dei job in background.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JobSettings {
    /// Job contemporanei (fetch, letture della dashboard). `None` = numero di core.
    pub max_concurrency: Option<usize>,
}

/// Comportamento generale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    /// All'avvio riapre l'ultimo workspace (altrimenti la schermata iniziale).
    pub reopen_last_workspace: bool,
    /// Date sempre come data e ora invece di "3 min fa".
    pub absolute_dates: bool,
    /// Tempi di caricamento e altri dati tecnici nella status bar.
    pub show_metrics: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            reopen_last_workspace: true,
            absolute_dates: false,
            show_metrics: false,
        }
    }
}

/// Valori predefiniti delle operazioni Git.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSettings {
    /// Pull: `merge`, `rebase` o `ff-only`.
    pub pull_mode: String,
    /// Sign-off attivo di default nei commit.
    pub signoff: bool,
    /// Lunghezza dell'oggetto del commit oltre cui compare un avviso.
    pub subject_limit: usize,
    /// Co-autori salvati (`Nome <email>`), proposti in ogni repository; nell'ordine in cui sono stati aggiunti.
    pub co_authors: Vec<String>,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self {
            pull_mode: "merge".into(),
            signoff: false,
            subject_limit: 72,
            co_authors: Vec::new(),
        }
    }
}

/// Opzioni del diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiffSettings {
    /// Confronta le righe ignorando gli spazi (solo visualizzazione).
    pub ignore_whitespace: bool,
    /// Righe invariate mostrate intorno a ogni modifica.
    pub context_lines: u32,
}

impl Default for DiffSettings {
    fn default() -> Self {
        Self {
            ignore_whitespace: false,
            context_lines: 3,
        }
    }
}

/// Rete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// Timeout di fetch, pull, push e clone, per repo.
    pub timeout_secs: u64,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self { timeout_secs: 300 }
    }
}

/// Operazioni di massa e import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BulkSettings {
    /// «Salta i repo con modifiche locali» attivo di default.
    pub skip_dirty: bool,
    /// Livelli di sottocartelle esaminati quando si cercano repository in una cartella.
    pub scan_depth: usize,
    /// Cartella proposta per i clone.
    pub clone_dir: Option<String>,
}

impl Default for BulkSettings {
    fn default() -> Self {
        Self {
            skip_dirty: true,
            scan_depth: 4,
            clone_dir: None,
        }
    }
}

/// Aggiornamenti dell'app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Cerca una nuova versione all'avvio (al più una volta al giorno).
    pub check_automatically: bool,
    /// Ultimo controllo riuscito, in secondi Unix.
    pub last_check: Option<i64>,
    /// Versione da non segnalare più nei controlli automatici («Salta questa versione»).
    pub skipped_version: Option<String>,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            check_automatically: true,
            last_check: None,
            skipped_version: None,
        }
    }
}

/// Un repository aperto di recente.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentRepo {
    pub path: PathBuf,
    /// Ultima apertura, in secondi Unix.
    pub opened: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub appearance: AppearanceSettings,
    pub git: GitSettings,
    pub diff: DiffSettings,
    pub network: NetworkSettings,
    pub bulk: BulkSettings,
    pub jobs: JobSettings,
    pub updates: UpdateSettings,
    /// Workspace aperto all'ultima chiusura (id).
    pub last_workspace: Option<String>,
    /// Comandi personalizzati usati di recente (il primo è il più recente).
    pub recent_commands: Vec<String>,
    /// Repository aperti di recente (il primo è il più recente), per la schermata iniziale e la palette.
    pub recent_repos: Vec<RecentRepo>,
    /// Layout dei pannelli per workspace (chiave: id del workspace, o `global` fuori da un workspace).
    pub layouts: BTreeMap<String, PanelLayout>,
    pub shortcuts: ShortcutSettings,
}

/// Il file delle impostazioni c'è, ma non si è potuto usare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSettings {
    pub error: String,
    /// Copia del file, se si è riusciti a farla.
    pub backup: Option<PathBuf>,
}

impl Settings {
    /// Repository recenti conservati.
    pub const MAX_RECENT_REPOS: usize = 12;

    /// Mette `path` in cima ai recenti (togliendo un'eventuale voce uguale) e tiene gli ultimi
    /// [`Self::MAX_RECENT_REPOS`]. `same` confronta due percorsi (maiuscole, separatori…).
    pub fn remember_repo(&mut self, path: &Path, opened: i64, same: impl Fn(&Path, &Path) -> bool) {
        self.recent_repos.retain(|r| !same(&r.path, path));
        self.recent_repos.insert(
            0,
            RecentRepo {
                path: path.to_path_buf(),
                opened,
            },
        );
        self.recent_repos.truncate(Self::MAX_RECENT_REPOS);
    }

    /// Legge le impostazioni; se il file manca o non è valido restituisce i default.
    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).0
    }

    /// Come [`Self::load_or_default`], con il motivo se il file c'è ma non si è potuto usare. In quel caso ne resta una
    /// copia `.bak`: il prossimo salvataggio lo sostituisce.
    pub fn load(path: &Path) -> (Self, Option<InvalidSettings>) {
        let error = match std::fs::read_to_string(path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(settings) => return (settings, None),
                Err(error) => error.message().to_owned(),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Self::default(), None),
            Err(error) => error.to_string(),
        };
        let backup = path.with_extension("toml.bak");
        let backup = std::fs::copy(path, &backup).is_ok().then_some(backup);
        tracing::warn!(path = %path.display(), ?backup, %error, "impostazioni non valide, uso i default");
        (Self::default(), Some(InvalidSettings { error, backup }))
    }

    /// Salva in modo atomico (file temporaneo + rename).
    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        let text = toml::to_string_pretty(self)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(io_err(&tmp))?;
        std::fs::rename(&tmp, path).map_err(io_err(path))
    }
}
