//! `dashboard_bench <paths.txt> [worker...]`: lettura dello stato di tutti i repo come fa la dashboard, con diversi
//! numeri di worker. Misura il tempo totale e la somma dei tempi per repo (per vedere quanto rende il parallelismo).

use std::sync::Arc;
use std::time::Duration;

use harmonia_git::GixBackend;
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry, ops};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let list = args
        .next()
        .ok_or("uso: dashboard_bench <paths.txt> [worker...]")?;
    let repos: Vec<RepoEntry> = std::fs::read_to_string(list)?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| RepoEntry::new(l.trim().into()))
        .collect();
    let workers: Vec<usize> = args.map(|a| a.parse()).collect::<Result<_, _>>()?;
    let workers = if workers.is_empty() {
        vec![1, 4, 8, 16]
    } else {
        workers
    };
    // Come l'app: un runner con un worker per core; `w` = limite di repo letti insieme.
    let runner = JobRunner::new(harmonia_workspace::jobs::default_workers());
    for w in workers {
        for round in 0..3 {
            let op = ops::snapshot_op(Arc::new(GixBackend::new()));
            let bulk = Bulk::start_limited(&runner, "bench", repos.clone(), false, op, Arc::new(|| {}), w);
            let total = loop {
                if let Some(t) = bulk.with(|s| s.finished) {
                    break t;
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            let (sum, max, failed) = bulk.with(|s| {
                let mut sum = Duration::ZERO;
                let mut max = Duration::ZERO;
                let mut failed = 0;
                for item in &s.items {
                    if let ItemState::Done(o) = &item.state {
                        match o {
                            Outcome::Ok(snap) => {
                                sum += snap.elapsed;
                                max = max.max(snap.elapsed);
                            }
                            _ => failed += 1,
                        }
                    }
                }
                (sum, max, failed)
            });
            println!(
                "limite {w:>2} giro {round}: totale {:>5} ms  somma per repo {:>6} ms  repo più lento {:>4} ms  falliti {failed}",
                total.as_millis(),
                sum.as_millis(),
                max.as_millis()
            );
        }
    }
    Ok(())
}
