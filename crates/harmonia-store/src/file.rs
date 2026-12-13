//! Lettura e scrittura dei file TOML dell'app (impostazioni, workspace, temi).

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::StoreError;

/// Un file c'è, ma non si è potuto usare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidFile {
    pub error: String,
    /// Copia del file, se si è riusciti a farla.
    pub backup: Option<PathBuf>,
}

pub(crate) fn io_err(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Legge un file TOML; se manca o non è valido restituisce il valore predefinito. Se il file c'è ma non si è potuto
/// usare lo dice, e ne resta una copia `.bak`: il prossimo salvataggio lo sostituisce.
pub fn load_toml<T: DeserializeOwned + Default>(path: &Path) -> (T, Option<InvalidFile>) {
    let error = match std::fs::read_to_string(path) {
        Ok(text) => match toml::from_str(&text) {
            Ok(value) => return (value, None),
            Err(error) => error.message().to_owned(),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (T::default(), None),
        Err(error) => error.to_string(),
    };
    let backup = path.with_extension("toml.bak");
    let backup = std::fs::copy(path, &backup).is_ok().then_some(backup);
    tracing::warn!(path = %path.display(), ?backup, %error, "file non valido, uso i valori predefiniti");
    (T::default(), Some(InvalidFile { error, backup }))
}

/// Salva `value` come TOML, in modo atomico.
pub fn save_toml(path: &Path, value: &impl Serialize) -> Result<(), StoreError> {
    write_atomic(path, &toml::to_string_pretty(value)?)
}

/// Scrive un file `.toml` creando la cartella se manca. Prima in un file temporaneo, poi lo rinomina: chi legge (o
/// osserva la cartella) non vede mai un file a metà.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io_err(parent))?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(io_err(&tmp))?;
    std::fs::rename(&tmp, path).map_err(io_err(path))
}
