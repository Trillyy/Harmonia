//! JobRunner e operazioni di massa: concorrenza limitata, un lock per repo, annullamento, report per repo.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harmonia_core::repo::{Cancel, Progress};
use harmonia_workspace::bulk::RepoOp;
use harmonia_workspace::{Bulk, ItemState, JobRunner, Outcome, RepoEntry};

fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond() {
        assert!(Instant::now() < deadline, "timeout in attesa di: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Misura il massimo numero di job contemporanei (globale e per repo).
#[derive(Default)]
struct Probe {
    running: AtomicUsize,
    max: AtomicUsize,
    per_repo: Mutex<std::collections::HashMap<PathBuf, usize>>,
    max_per_repo: AtomicUsize,
}

impl Probe {
    fn run(&self, repo: &PathBuf) {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.max.fetch_max(now, Ordering::SeqCst);
        {
            let mut m = self.per_repo.lock().unwrap();
            let n = m.entry(repo.clone()).or_default();
            *n += 1;
            self.max_per_repo.fetch_max(*n, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(20));
        *self.per_repo.lock().unwrap().get_mut(repo).unwrap() -= 1;
        self.running.fetch_sub(1, Ordering::SeqCst);
    }
}

#[test]
fn concurrency_is_limited_and_exclusive_jobs_are_serialized_per_repo() {
    let runner = JobRunner::new(3);
    let probe = Arc::new(Probe::default());
    let done = Arc::new(AtomicUsize::new(0));
    // 4 job esclusivi sullo stesso repo + 8 su repo diversi.
    let repos: Vec<PathBuf> = (0..4)
        .map(|_| "same".into())
        .chain((0..8).map(|i| format!("r{i}").into()))
        .collect();
    for repo in repos {
        let (probe, done) = (Arc::clone(&probe), Arc::clone(&done));
        runner.submit(repo.clone(), true, move || {
            probe.run(&repo);
            done.fetch_add(1, Ordering::SeqCst);
        });
    }
    wait_until("tutti i job", || done.load(Ordering::SeqCst) == 12);
    assert!(probe.max.load(Ordering::SeqCst) <= 3, "mai più di 3 job insieme");
    assert!(
        probe.max.load(Ordering::SeqCst) >= 2,
        "repo diversi devono lavorare in parallelo"
    );
    assert_eq!(
        probe.max_per_repo.load(Ordering::SeqCst),
        1,
        "un solo job esclusivo per repo alla volta"
    );
}

#[test]
fn read_jobs_do_not_wait_for_the_repo_lock() {
    let runner = JobRunner::new(4);
    let probe = Arc::new(Probe::default());
    let done = Arc::new(AtomicUsize::new(0));
    for _ in 0..4 {
        let (probe, done) = (Arc::clone(&probe), Arc::clone(&done));
        runner.submit("same".into(), false, move || {
            probe.run(&"same".into());
            done.fetch_add(1, Ordering::SeqCst);
        });
    }
    wait_until("letture", || done.load(Ordering::SeqCst) == 4);
    assert!(
        probe.max_per_repo.load(Ordering::SeqCst) > 1,
        "le letture sullo stesso repo girano insieme"
    );
}

#[test]
fn a_panicking_job_does_not_kill_the_pool() {
    let runner = JobRunner::new(1);
    runner.submit("a".into(), true, || panic!("job rotto (atteso dal test)"));
    let ok = Arc::new(AtomicUsize::new(0));
    let ok2 = Arc::clone(&ok);
    runner.submit("a".into(), true, move || {
        ok2.fetch_add(1, Ordering::SeqCst);
    });
    wait_until("job dopo il panic", || ok.load(Ordering::SeqCst) == 1);
}

fn entries(n: usize) -> Vec<RepoEntry> {
    (0..n)
        .map(|i| RepoEntry::new(format!("repo-{i}").into()))
        .collect()
}

#[test]
fn bulk_reports_every_repo_and_does_not_stop_at_the_first_failure() {
    let runner = JobRunner::new(2);
    let op: Arc<RepoOp<usize>> = Arc::new(
        |entry: &RepoEntry, _: &Cancel, progress: &mut dyn FnMut(Progress)| {
            progress(Progress {
                message: "lavoro".into(),
                percent: Some(50),
            });
            match entry
                .path
                .to_string_lossy()
                .trim_start_matches("repo-")
                .parse::<usize>()
                .unwrap()
            {
                1 => Outcome::Failed("rotto".into()),
                3 => Outcome::Skipped("niente da fare".into()),
                n => Outcome::Ok(n),
            }
        },
    );
    let bulk = Bulk::start(&runner, "prova", entries(5), true, op, Arc::new(|| {}));
    wait_until("fine del bulk", || bulk.is_finished());
    bulk.with(|s| {
        let c = s.counts();
        assert_eq!((c.total, c.done, c.ok, c.failed, c.skipped), (5, 5, 3, 1, 1));
        assert!(s.finished.is_some());
        assert!(matches!(&s.items[1].state, ItemState::Done(Outcome::Failed(e)) if e == "rotto"));
        assert!(s.items.iter().all(|i| i.elapsed.is_some()));
    });
}

#[test]
fn cancelling_a_bulk_stops_running_jobs_and_skips_queued_ones() {
    let runner = JobRunner::new(1);
    let started = Arc::new(AtomicUsize::new(0));
    let s2 = Arc::clone(&started);
    let op: Arc<RepoOp<()>> = Arc::new(
        move |_: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            s2.fetch_add(1, Ordering::SeqCst);
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            Outcome::Skipped("annullato".into())
        },
    );
    let bulk = Bulk::start(&runner, "lungo", entries(4), true, op, Arc::new(|| {}));
    wait_until("primo job avviato", || started.load(Ordering::SeqCst) == 1);
    bulk.cancel();
    wait_until("fine dopo l'annullamento", || bulk.is_finished());
    assert_eq!(
        started.load(Ordering::SeqCst),
        1,
        "i job in coda non devono partire"
    );
    bulk.with(|s| assert_eq!(s.counts().skipped, 4));
}

#[test]
fn empty_bulk_is_immediately_finished() {
    let runner = JobRunner::new(1);
    let op: Arc<RepoOp<()>> =
        Arc::new(|_: &RepoEntry, _: &Cancel, _: &mut dyn FnMut(Progress)| Outcome::Ok(()));
    let bulk = Bulk::start(&runner, "vuoto", Vec::new(), false, op, Arc::new(|| {}));
    assert!(bulk.is_finished());
}

/// `start_limited` (dashboard): al più N repo insieme anche con un runner più largo, nell'ordine dato, e
/// l'annullamento salta i repo non ancora partiti senza fermare la catena.
#[test]
fn limited_bulk_caps_parallelism_keeps_order_and_can_be_cancelled() {
    let runner = JobRunner::new(8);
    let probe = Arc::new(Probe::default());
    let order = Arc::new(Mutex::new(Vec::new()));
    let (p2, o2) = (Arc::clone(&probe), Arc::clone(&order));
    let op: Arc<RepoOp<()>> = Arc::new(
        move |entry: &RepoEntry, _: &Cancel, _: &mut dyn FnMut(Progress)| {
            o2.lock().unwrap().push(entry.path.clone());
            p2.run(&entry.path);
            Outcome::Ok(())
        },
    );
    let repos = entries(8);
    let expected: Vec<PathBuf> = repos.iter().map(|r| r.path.clone()).collect();
    let bulk = Bulk::start_limited(
        &runner,
        "stato",
        repos,
        false,
        Arc::clone(&op),
        Arc::new(|| {}),
        2,
    );
    wait_until("fine del bulk limitato", || bulk.is_finished());
    assert_eq!(probe.max.load(Ordering::SeqCst), 2, "esattamente 2 repo insieme");
    // La coda è FIFO; con 2 corsie due repo vicini possono registrarsi invertiti, mai più lontani di così.
    let started: Vec<usize> = order
        .lock()
        .unwrap()
        .iter()
        .map(|p| expected.iter().position(|e| e == p).unwrap())
        .collect();
    assert_eq!(started.len(), 8);
    for (k, i) in started.iter().enumerate() {
        assert!(i.abs_diff(k) <= 1, "i repo partono nell'ordine dato: {started:?}");
    }
    bulk.with(|s| assert_eq!(s.counts().ok, 8));

    // Annullamento: 1 corsia, il primo repo attende l'annullamento, gli altri vanno saltati.
    let started = Arc::new(AtomicUsize::new(0));
    let s2 = Arc::clone(&started);
    let op: Arc<RepoOp<()>> = Arc::new(
        move |_: &RepoEntry, cancel: &Cancel, _: &mut dyn FnMut(Progress)| {
            s2.fetch_add(1, Ordering::SeqCst);
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            Outcome::Skipped("annullato".into())
        },
    );
    let bulk = Bulk::start_limited(&runner, "lungo", entries(5), false, op, Arc::new(|| {}), 1);
    wait_until("primo repo avviato", || started.load(Ordering::SeqCst) == 1);
    bulk.cancel();
    wait_until("fine dopo l'annullamento", || bulk.is_finished());
    assert_eq!(started.load(Ordering::SeqCst), 1);
    bulk.with(|s| assert_eq!(s.counts().skipped, 5));
}
