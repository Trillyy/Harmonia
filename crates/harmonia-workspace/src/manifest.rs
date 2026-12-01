//! Manifest `harmonia.toml` (PLAN.md §4.4): descrive un workspace in modo versionabile e condivisibile.
//!
//! ```toml
//! [workspace]
//! name = "ecommerce-platform"
//! root = "."                 # opzionale, relativo alla cartella del manifest
//!
//! [[repo]]
//! name   = "orders"
//! url    = "git@github.com:acme/orders.git"
//! path   = "services/orders"  # relativo a root
//! branch = "develop"
//! tags   = ["core"]
//! ```

use harmonia_i18n::tr;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::model::{RepoEntry, Workspace};

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("{}", tr().err_manifest_read(.0.display(), .1))]
    Io(PathBuf, std::io::Error),
    #[error("{}", tr().err_manifest_invalid(.0))]
    Parse(#[from] toml::de::Error),
    #[error("{}", tr().err_manifest_repo_location(.0))]
    MissingLocation(String),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    workspace: WorkspaceSection,
    #[serde(default)]
    repo: Vec<RepoSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceSection {
    name: String,
    #[serde(default)]
    root: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoSection {
    name: Option<String>,
    url: Option<String>,
    path: Option<PathBuf>,
    branch: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

/// Repo del manifest con l'indicazione se esiste già sul disco.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestRepo {
    pub entry: RepoEntry,
    /// La cartella esiste e contiene un repository (altrimenti va clonato, M4).
    pub present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedManifest {
    pub name: String,
    pub repos: Vec<ManifestRepo>,
}

impl LoadedManifest {
    /// Nuovo workspace con tutti i repo del manifest (anche quelli ancora da clonare).
    pub fn to_workspace(&self) -> Workspace {
        let mut ws = Workspace::new(self.name.clone());
        ws.add_repos(self.repos.iter().map(|r| r.entry.clone()));
        ws
    }
}

/// Nome della cartella da un URL (`git@host:acme/orders.git` → `orders`), come fa `git clone`.
pub fn dir_from_url(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Interpreta il testo di un manifest; i percorsi relativi partono da `base` (la cartella del file).
pub fn parse(text: &str, base: &Path) -> Result<LoadedManifest, ManifestError> {
    let manifest: Manifest = toml::from_str(text)?;
    let root = match &manifest.workspace.root {
        Some(r) if r.is_absolute() => r.clone(),
        Some(r) => base.join(r),
        None => base.to_path_buf(),
    };
    let mut repos = Vec::with_capacity(manifest.repo.len());
    for r in manifest.repo {
        let label = r.name.clone().or_else(|| r.url.clone()).unwrap_or_default();
        // Senza `path` la cartella prende il nome dal repo dell'URL, come fa `git clone`.
        let rel = match (&r.path, r.url.as_deref().and_then(dir_from_url)) {
            (Some(p), _) => p.clone(),
            (None, Some(from_url)) => PathBuf::from(from_url),
            (None, None) => return Err(ManifestError::MissingLocation(label)),
        };
        let path = if rel.is_absolute() { rel } else { root.join(rel) };
        let path = normalize(&path);
        let present = path.join(".git").exists() || path.join("HEAD").is_file();
        let entry = RepoEntry {
            path,
            alias: r.name,
            url: r.url,
            branch: r.branch,
            tags: r.tags,
        };
        repos.push(ManifestRepo { entry, present });
    }
    Ok(LoadedManifest {
        name: manifest.workspace.name,
        repos,
    })
}

pub fn load(path: &Path) -> Result<LoadedManifest, ManifestError> {
    let text = std::fs::read_to_string(path).map_err(|e| ManifestError::Io(path.to_path_buf(), e))?;
    let base = path.parent().unwrap_or(Path::new("."));
    parse(&text, base)
}

/// Rimuove i `.` e risolve i `..` senza toccare il filesystem (le cartelle possono non esistere ancora).
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
