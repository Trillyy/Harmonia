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

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: AppearanceSettings,
    pub jobs: JobSettings,
    /// Workspace aperto all'ultima chiusura (id).
    pub last_workspace: Option<String>,
    /// Comandi personalizzati usati di recente (il primo è il più recente).
    pub recent_commands: Vec<String>,
    /// Layout dei pannelli per workspace (chiave: id del workspace, o `global` fuori da un workspace).
    pub layouts: BTreeMap<String, PanelLayout>,
    pub shortcuts: ShortcutSettings,
}

impl Settings {
    /// Legge le impostazioni; se il file manca o non è valido restituisce i default.
    pub fn load_or_default(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|error| {
                tracing::warn!(path = %path.display(), %error, "impostazioni non valide, uso i default");
                Self::default()
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "impostazioni illeggibili, uso i default");
                Self::default()
            }
        }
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
