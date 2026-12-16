//! Tipi di dominio puri di Harmonia: repository, commit, ref, layout del grafo.
//!
//! Questo crate non fa I/O.

pub mod ansi;
pub mod conflict;
pub mod diff;
pub mod graph;
pub mod history;
pub mod inline;
pub mod patch;
pub mod repo;
pub mod sync;

use std::fmt;

/// Id di un oggetto Git (SHA-1 a 20 byte o SHA-256 a 32 byte).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Oid {
    len: u8,
    bytes: [u8; 32],
}

impl Oid {
    /// `None` se la lunghezza non è 20 o 32 byte.
    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        if raw.len() != 20 && raw.len() != 32 {
            return None;
        }
        let mut bytes = [0; 32];
        bytes[..raw.len()].copy_from_slice(raw);
        #[allow(clippy::cast_possible_truncation)]
        Some(Self {
            len: raw.len() as u8,
            bytes,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    /// Esadecimale abbreviato (`n` caratteri).
    pub fn short(&self, n: usize) -> String {
        let mut s = self.to_string();
        s.truncate(n);
        s
    }
}

impl fmt::Display for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.as_bytes() {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Oid({})", self.short(10))
    }
}

/// Tipo di riferimento Git, usato per scegliere il colore dell'etichetta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Head,
    LocalBranch,
    RemoteBranch,
    Tag,
    Stash,
}

/// Etichetta mostrata accanto a un commit nel grafo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefLabel {
    /// Nome breve (`main`, `origin/main`, `v1.0`).
    pub name: String,
    pub kind: RefKind,
    /// Per i branch locali: è il branch su cui punta HEAD.
    pub is_head: bool,
}
