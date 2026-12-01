//! Misura open/head/status/refs: `cargo run --release -p harmonia-git --example repo_bench -- <repo> [ripetizioni]`.

use std::time::{Duration, Instant};

use harmonia_git::{GitBackend, GixBackend};

fn time<T>(samples: &mut Vec<Duration>, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    samples.push(start.elapsed());
    out
}

fn summary(name: &str, samples: &mut [Duration]) {
    samples.sort();
    let median = samples[samples.len() / 2];
    let max = samples[samples.len() - 1];
    println!("{name:<7} mediana {median:>10.2?}   max {max:>10.2?}");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("uso: repo_bench <repo> [ripetizioni]")?;
    let runs: usize = std::env::args().nth(2).map_or(Ok(10), |s| s.parse())?;
    let backend = GixBackend::new();
    let (mut open, mut head, mut status, mut refs) = (vec![], vec![], vec![], vec![]);
    let mut last = None;
    for _ in 0..runs {
        let repo = time(&mut open, || backend.open(path.as_ref()))?;
        time(&mut head, || backend.head(&repo))?;
        let s = time(&mut status, || backend.status(&repo))?;
        let r = time(&mut refs, || backend.refs(&repo))?;
        last = Some((repo, s, r));
    }
    summary("open", &mut open);
    summary("head", &mut head);
    summary("status", &mut status);
    summary("refs", &mut refs);
    if let Some((repo, s, r)) = last {
        println!(
            "\n{} — {:?}, upstream {:?}, in corso {:?}",
            repo.display_name(),
            s.head,
            s.upstream,
            s.in_progress
        );
        println!("file: {} (conflitti {})", s.files.len(), s.conflicts());
        for f in s.files.iter().take(15) {
            let l = |c: &Option<harmonia_core::repo::Change>| {
                c.as_ref().map_or(' ', harmonia_core::repo::Change::letter)
            };
            println!(
                "  {}{}{} {}",
                l(&f.staged),
                l(&f.unstaged),
                if f.conflicted { "!" } else { " " },
                f.path.display()
            );
        }
        println!(
            "ref: {} locali, {} remoti, {} tag, {} stash, remote {:?}",
            r.local.len(),
            r.remote.len(),
            r.tags.len(),
            r.stashes.len(),
            r.remotes.iter().map(|x| x.name.as_str()).collect::<Vec<_>>()
        );
        for b in r.local.iter().take(10) {
            println!(
                "  {}{} → {:?}",
                if b.is_head { "* " } else { "  " },
                b.name,
                b.upstream
            );
        }
        for s in &r.stashes {
            println!("  stash@{{{}}} {}", s.index, s.message);
        }
    }
    Ok(())
}
