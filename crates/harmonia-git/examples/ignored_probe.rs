//! `ignored_probe <repo> <path-relativo>...`: stampa se ogni path è ignorato.

use harmonia_git::{GitBackend, GixBackend};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let repo_path = args.next().ok_or("uso: ignored_probe <repo> <path>...")?;
    let paths: Vec<std::path::PathBuf> = args.map(Into::into).collect();
    let backend = GixBackend::new();
    let repo = backend.open(repo_path.as_ref())?;
    let started = std::time::Instant::now();
    let ignored = backend.ignored(&repo, &paths)?;
    let elapsed = started.elapsed();
    for (p, i) in paths.iter().zip(ignored) {
        println!("{:<9} {}", if i { "ignorato" } else { "tracciato" }, p.display());
    }
    println!("({} path in {elapsed:?})", paths.len());
    Ok(())
}
