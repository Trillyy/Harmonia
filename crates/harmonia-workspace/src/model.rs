//! Workspace: gruppo nominato di repository. Un repo può stare in più workspace.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::tools::Tools;

/// Identificativo stabile di un workspace (non cambia rinominandolo).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkspaceId(pub String);

impl WorkspaceId {
    /// Nuovo id unico: istante di creazione in base 36 più un contatore di processo.
    pub fn generate() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(format!("ws-{}-{n}", radix36(nanos)))
    }
}

fn radix36(mut n: u128) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoEntry {
    /// Percorso assoluto della working tree (o del repo bare).
    pub path: PathBuf,
    /// Nome mostrato; se assente si usa il nome della cartella.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// URL del remote (dal manifest): permette di clonare il repo se manca (M4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Branch di default dichiarato nel manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

impl RepoEntry {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            alias: None,
            url: None,
            branch: None,
            tags: Vec::new(),
        }
    }

    pub fn name(&self) -> String {
        self.alias.clone().unwrap_or_else(|| {
            self.path.file_name().map_or_else(
                || self.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        })
    }
}

/// Identità git (`user.name`, `user.email`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

impl Identity {
    /// Nome non vuoto ed email con una `@`.
    pub fn is_valid(&self) -> bool {
        !self.name.trim().is_empty() && self.email.trim().contains('@')
    }
}

impl std::fmt::Display for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} <{}>", self.name, self.email)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    /// Tema usato quando il workspace è attivo (sostituisce quello globale). `None` = tema globale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Identità git dei repo del workspace: si scrive nella configurazione locale di ogni repo con l'operazione
    /// di massa e in quelli clonati nel workspace. Personale: non va nel manifest condiviso.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<Identity>,
    /// Comandi e variabili d'ambiente che valgono per tutti i repo del workspace.
    #[serde(default, flatten)]
    pub tools: Tools,
    #[serde(default, rename = "repo")]
    pub repos: Vec<RepoEntry>,
}

impl Workspace {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: WorkspaceId::generate(),
            name: name.into(),
            theme: None,
            identity: None,
            tools: Tools::default(),
            repos: Vec::new(),
        }
    }

    /// Aggiunge i repo non già presenti (confronto sul percorso). Restituisce quanti sono stati aggiunti.
    pub fn add_repos(&mut self, entries: impl IntoIterator<Item = RepoEntry>) -> usize {
        let mut added = 0;
        for entry in entries {
            if !self.contains(&entry.path) {
                self.repos.push(entry);
                added += 1;
            }
        }
        self.repos.sort_by_key(|r| r.name().to_lowercase());
        added
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.repos.iter().any(|r| same_path(&r.path, path))
    }

    pub fn remove_repo(&mut self, path: &Path) -> bool {
        let before = self.repos.len();
        self.repos.retain(|r| !same_path(&r.path, path));
        self.repos.len() != before
    }
}

/// Repository singolo nella barra laterale, fuori da ogni workspace: si apre direttamente, senza dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingleRepo {
    pub path: PathBuf,
}

impl SingleRepo {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn entry(&self) -> RepoEntry {
        RepoEntry::new(self.path.clone())
    }

    pub fn name(&self) -> String {
        self.entry().name()
    }
}

/// Stesso percorso? Confronta i componenti (su Windows `/` e `\` sono equivalenti, così come una barra finale)
/// ignorando maiuscole/minuscole su Windows e macOS, che hanno filesystem case-insensitive.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let fold = cfg!(any(windows, target_os = "macos"));
    let mut ca = a.components();
    let mut cb = b.components();
    loop {
        match (ca.next(), cb.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                let (x, y) = (x.as_os_str().to_string_lossy(), y.as_os_str().to_string_lossy());
                let equal = if fold {
                    x.to_lowercase() == y.to_lowercase()
                } else {
                    x == y
                };
                if !equal {
                    return false;
                }
            }
            _ => return false,
        }
    }
}
