//! `fetch_probe <repo>`: esegue un fetch e stampa progresso, esito e tempo.

use std::time::{Duration, Instant};

use harmonia_core::repo::Cancel;
use harmonia_git::{GitBackend, GixBackend};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("uso: fetch_probe <repo>")?;
    let backend = GixBackend::new();
    let repo = backend.open(path.as_ref())?;
    let started = Instant::now();
    let result = backend.fetch(&repo, Duration::from_secs(300), &Cancel::default(), &mut |p| {
        println!("  progresso: {:?} {}", p.percent, p.message);
    });
    println!("esito: {result:?} in {:?}", started.elapsed());
    println!("ultimo fetch: {:?}", backend.last_fetch(&repo));
    Ok(())
}
