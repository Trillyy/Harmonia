//! Persistenza dei workspace in `workspaces.toml` (config dir). File illeggibile → nessun workspace e un avviso,
//! mai un blocco dell'avvio; il file rotto viene conservato come `.bak` per non perdere dati al salvataggio.

use std::path::{Path, PathBuf};

use harmonia_store::{InvalidFile, StoreError};
use serde::{Deserialize, Serialize};

use crate::model::{SingleRepo, Workspace, same_path};
use crate::tools::{EnvVar, RepoTools, Tools};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceList {
    #[serde(default, rename = "workspace")]
    pub workspaces: Vec<Workspace>,
    /// Repository singoli della barra laterale.
    #[serde(default, rename = "single_repo", skip_serializing_if = "Vec::is_empty")]
    pub singles: Vec<SingleRepo>,
    /// Comandi e variabili dei singoli repository, per percorso (valgono in ogni workspace che li contiene).
    #[serde(default, rename = "repo_tools", skip_serializing_if = "Vec::is_empty")]
    pub repo_tools: Vec<RepoTools>,
    /// Variabili d'ambiente globali, passate a ogni comando prima di quelle del workspace e del repository.
    #[serde(default, rename = "global_env", skip_serializing_if = "Vec::is_empty")]
    pub global_env: Vec<EnvVar>,
}

impl WorkspaceList {
    /// Legge i workspace (vedi [`harmonia_store::load_toml`]).
    pub fn load(path: &Path) -> (Self, Option<InvalidFile>) {
        harmonia_store::load_toml(path)
    }

    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        harmonia_store::save_toml(path, self)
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

    /// Comandi e variabili propri del repository in `path`, se ne ha.
    pub fn repo_tools(&self, path: &Path) -> Option<&Tools> {
        self.repo_tools
            .iter()
            .find(|r| same_path(&r.path, path))
            .map(|r| &r.tools)
    }

    /// Sostituisce comandi e variabili del repository in `path`; vuoti, la voce si toglie.
    pub fn set_repo_tools(&mut self, path: &Path, tools: Tools) {
        self.repo_tools.retain(|r| !same_path(&r.path, path));
        if !tools.is_empty() {
            self.repo_tools.push(RepoTools {
                path: path.to_path_buf(),
                tools,
            });
        }
    }

    pub fn remove_single(&mut self, path: &Path) -> bool {
        let before = self.singles.len();
        self.singles.retain(|r| !same_path(&r.path, path));
        self.singles.len() != before
    }
}
