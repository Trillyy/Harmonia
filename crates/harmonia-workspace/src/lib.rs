//! Workspace (gruppi di repo), manifest `harmonia.toml`, job runner e operazioni di massa (PLAN.md §2.2, M2/M4).
//!
//! Le operazioni di massa sono un fan-out di operazioni sul singolo repo (`harmonia-git`): qui non c'è logica
//! Git duplicata, solo orchestrazione, concorrenza e report.

pub mod bulk;
pub mod command;
pub mod coordinated;
pub mod jobs;
pub mod manifest;
pub mod model;
pub mod ops;
pub mod rules;
pub mod scan;
pub mod search;
pub mod store;
pub mod terminal;
pub mod tools;

pub use bulk::{Bulk, BulkItem, BulkState, Counts, ItemState, Outcome};
pub use jobs::{JobRunner, RunnerHandle};
pub use model::{RepoEntry, SingleRepo, Workspace, WorkspaceId};
pub use store::WorkspaceList;
pub use tools::{CustomCommand, EnvVar, RepoTools, Tools};
