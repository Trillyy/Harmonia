//! `diff_probe <repo> <commit-sha-completo>`: stampa file cambiati e diff unificati, con i tempi.

use harmonia_core::Oid;
use harmonia_core::diff::{DiffContent, DiffRow, LineKind};
use harmonia_git::{GitBackend, GixBackend};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (repo_path, sha) = (
        args.next().ok_or("uso: diff_probe <repo> <sha>")?,
        args.next().ok_or("sha")?,
    );
    let bytes: Vec<u8> = (0..sha.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&sha[i..i + 2], 16))
        .collect::<Result<_, _>>()?;
    let id = Oid::from_bytes(&bytes).ok_or("sha non valido")?;
    let backend = GixBackend::new();
    let repo = backend.open(repo_path.as_ref())?;
    let started = std::time::Instant::now();
    let detail = backend.commit(&repo, &id)?;
    eprintln!("commit: {} file in {:?}", detail.files.len(), started.elapsed());
    println!(
        "{} <{}>\n{}",
        detail.author.name,
        detail.author.email,
        detail.message.trim_end()
    );
    for f in &detail.files {
        println!("{} {}", f.change.letter(), f.path.display());
    }
    for f in &detail.files {
        let started = std::time::Instant::now();
        let d = backend.file_diff(&repo, f)?;
        eprintln!("diff {}: {:?}", f.path.display(), started.elapsed());
        println!("--- {}", f.path.display());
        match d.content {
            DiffContent::Text { rows, .. } => {
                for row in rows {
                    match row {
                        DiffRow::Hunk(h) => println!("{h}"),
                        DiffRow::Line(l) => {
                            let p = match l.kind {
                                LineKind::Context => ' ',
                                LineKind::Added => '+',
                                LineKind::Removed => '-',
                            };
                            println!("{p}{}", l.text);
                        }
                    }
                }
            }
            other => println!("{other:?}"),
        }
    }
    Ok(())
}
