//! Misura il caricamento della history senza GUI: `cargo run --release -p harmonia-git --example history_bench -- <repo>`.

use std::time::{Duration, Instant};

use harmonia_core::history::{CommitOrder, LoadState};
use std::sync::Arc;

use harmonia_git::history::HistoryLoader;
use harmonia_git::{GitBackend, GixBackend, LogQuery};

fn main() {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("uso: history_bench <repo> [auto|date|git-date|topo]");
        std::process::exit(2);
    };
    let order = std::env::args()
        .nth(2)
        .map_or(Some(CommitOrder::Auto), |s| CommitOrder::parse(&s))
        .unwrap_or_else(|| {
            eprintln!("ordine non valido: auto | date | git-date | topo");
            std::process::exit(2);
        });
    let started = Instant::now();
    let backend: Arc<dyn GitBackend> = Arc::new(GixBackend::new());
    let repo = match backend.open(path.as_ref()) {
        Ok(repo) => repo,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let loader = HistoryLoader::spawn(
        backend,
        repo,
        LogQuery {
            order,
            ..LogQuery::default()
        },
        || {},
    );
    loop {
        std::thread::sleep(Duration::from_millis(5));
        let h = loader
            .history
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(h.state, LoadState::Loading) {
            continue;
        }
        println!(
            "ordine={order:?}→{:?} stato={:?} commit={} prima_pagina={:?} totale={:?} colonne_max={} larghezza_mediana={} larghezza_p95={} lane_attive_fine={} heap≈{} MB autori={}",
            h.order,
            h.state,
            h.len(),
            h.first_page,
            started.elapsed(),
            h.graph.max_cols(),
            h.graph.width_percentile(0.5),
            h.graph.width_percentile(0.95),
            h.graph.active_lanes(),
            h.heap_bytes() / (1024 * 1024),
            h.authors.len(),
        );
        break;
    }
}
