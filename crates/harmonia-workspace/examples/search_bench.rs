//! `search_bench <repo> <testo>...`: costruzione dell'indice e tempo di ricerca.

use std::sync::Arc;
use std::time::Instant;

use harmonia_core::repo::Cancel;
use harmonia_git::GixBackend;
use harmonia_workspace::RepoEntry;
use harmonia_workspace::search::{Query, RepoIndex, search_cancellable};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("uso: search_bench <repo> <testo>...")?;
    let backend = GixBackend::new();
    let index = Arc::new(RepoIndex::build(
        &backend,
        &RepoEntry::new(path.into()),
        &Cancel::default(),
    )?);
    println!(
        "indice: {} commit in {:?}, ~{} MB",
        index.len(),
        index.built_in,
        index.heap_bytes() / (1024 * 1024)
    );
    let indices = [index];
    for text in args {
        let q = Query::new(&text).ok_or("testo vuoto")?;
        let started = Instant::now();
        let results = search_cancellable(&indices, &q, 500, &Cancel::default()).ok_or("annullata")?;
        println!(
            "'{text}': {} risultati ({} mostrati, max 500) in {:?}",
            results.total,
            results.hits.len(),
            started.elapsed()
        );
    }
    Ok(())
}
