//! Persistenza dei workspace in `workspaces.toml` (config dir). File illeggibile → nessun workspace + warning,
//! mai un blocco dell'avvio; il file rotto viene conservato come `.bak` per non perdere dati al salvataggio.

use harmonia_i18n::tr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{SingleRepo, Workspace, same_path};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceList {
    #[serde(default, rename = "workspace")]
    pub workspaces: Vec<Workspace>,
    /// Repository singoli della barra laterale.
    #[serde(default, rename = "single_repo", skip_serializing_if = "Vec::is_empty")]
    pub singles: Vec<SingleRepo>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{}", tr().err_store_io(.0, .1))]
    Io(String, std::io::Error),
    #[error("{}", tr().err_workspaces_serialize(.0))]
    Serialize(#[from] toml::ser::Error),
}

impl WorkspaceList {
    pub fn load_or_default(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "workspace illeggibili");
                return Self::default();
            }
        };
        toml::from_str(&text).unwrap_or_else(|error| {
            let backup = path.with_extension("toml.bak");
            let _ = std::fs::copy(path, &backup);
            tracing::error!(path = %path.display(), backup = %backup.display(), %error, "workspace non validi, copia di sicurezza creata");
            Self::default()
        })
    }

    /// Salva in modo atomico (file temporaneo + rename).
    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        let io = |p: &Path| {
            let p = p.display().to_string();
            move |e| StoreError::Io(p, e)
        };
        let text = toml::to_string_pretty(self)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(io(&tmp))?;
        std::fs::rename(&tmp, path).map_err(io(path))
    }

    pub fn get(&self, id: &crate::model::WorkspaceId) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| &w.id == id)
    }

    pub fn get_mut(&mut self, id: &crate::model::WorkspaceId) -> Option<&mut Workspace> {
        self.workspaces.iter_mut().find(|w| &w.id == id)
    }

    pub fn single(&self, path: &Path) -> Option<&SingleRepo> {
        self.singles.iter().find(|r| same_path(&r.path, path))
    }

    /// Aggiunge un repo singolo (ordinati per nome). `false` se c'era già.
    pub fn add_single(&mut self, path: PathBuf) -> bool {
        if self.single(&path).is_some() {
            return false;
        }
        self.singles.push(SingleRepo::new(path));
        self.singles.sort_by_key(|r| r.name().to_lowercase());
        true
    }

    pub fn remove_single(&mut self, path: &Path) -> bool {
        let before = self.singles.len();
        self.singles.retain(|r| !same_path(&r.path, path));
        self.singles.len() != before
    }
}
