//! Operazioni che riscrivono la storia del branch: reset nei quattro modi, rebase interattivo (riordino, reword,
//! fixup, drop, dalla radice, piani non validi, conflitti) e reflog, da cui "Annulla ultima operazione" ricava dove
//! riportare il branch. Lo stato risultante si legge con git stesso.

#![allow(clippy::unwrap_used)]

mod fixture;

use fixture::Fixture;
use harmonia_core::Oid;
use harmonia_core::repo::{InProgress, Integration, RebaseAction, RebaseStep, ResetMode, Sequence};
use harmonia_git::GitBackend;

fn porcelain(fx: &Fixture, repo: &str) -> String {
    fx.git(repo, &["status", "--porcelain"])
}

/// Oggetti dei commit da HEAD (escluso) indietro fino a `base`, dal più vecchio.
fn subjects_since(fx: &Fixture, repo: &str, base: &str) -> Vec<String> {
    fx.git(
        repo,
        &["log", "--reverse", "--format=%s", &format!("{base}..HEAD")],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

fn step(id: Oid, action: RebaseAction) -> RebaseStep {
    RebaseStep { id, action }
}

/// Repo `r` con `base` e poi un commit per lettera, ognuno aggiunge `<lettera>.txt`.
fn letters(fx: &Fixture, letters: &[&str]) -> Vec<Oid> {
    fx.init("r");
    fx.write("r/base.txt", "base\n");
    fx.commit_all("r", "base");
    fx.git("r", &["tag", "base"]);
    letters
        .iter()
        .map(|l| {
            fx.write(&format!("r/{l}.txt"), &format!("{l}\n"));
            fx.commit_all("r", l)
        })
        .collect()
}

#[test]
fn reset_soft_mixed_hard_and_keep() {
    let fx = Fixture::new();
    fx.init("r");
    let mut ids = Vec::new();
    for v in ["1", "2", "3"] {
        fx.write("r/f.txt", &format!("{v}\n"));
        fx.write("r/g.txt", "g\n");
        ids.push(fx.commit_all("r", v));
    }
    let (b, h) = fx.open("r");
    let first = ids[0].to_string();
    let last = ids[2].to_string();

    b.reset(&h, &first, ResetMode::Soft).unwrap();
    assert_eq!(fx.rev("r", "HEAD"), ids[0]);
    assert_eq!(
        porcelain(&fx, "r"),
        "M  f.txt\n",
        "soft: le modifiche restano in stage"
    );

    b.reset(&h, &last, ResetMode::Hard).unwrap();
    b.reset(&h, &first, ResetMode::Mixed).unwrap();
    assert_eq!(
        porcelain(&fx, "r"),
        " M f.txt\n",
        "mixed: restano nei file, fuori dallo stage"
    );

    fx.write("r/f.txt", "locale\n");
    b.reset(&h, &first, ResetMode::Hard).unwrap();
    assert_eq!(porcelain(&fx, "r"), "", "hard: file e stage al commit scelto");
    assert_eq!(std::fs::read_to_string(fx.path("r/f.txt")).unwrap(), "1\n");

    // Keep: una modifica a un file che il reset non tocca sopravvive; una su un file che cambierebbe lo blocca.
    b.reset(&h, &last, ResetMode::Hard).unwrap();
    fx.write("r/g.txt", "g locale\n");
    b.reset(&h, &first, ResetMode::Keep).unwrap();
    assert_eq!(fx.rev("r", "HEAD"), ids[0]);
    assert_eq!(std::fs::read_to_string(fx.path("r/g.txt")).unwrap(), "g locale\n");
    b.reset(&h, &last, ResetMode::Hard).unwrap();
    fx.write("r/f.txt", "locale\n");
    assert!(b.reset(&h, &first, ResetMode::Keep).is_err());
    assert_eq!(
        fx.rev("r", "HEAD"),
        ids[2],
        "keep rifiutato: il branch non si sposta"
    );
    assert_eq!(std::fs::read_to_string(fx.path("r/f.txt")).unwrap(), "locale\n");
}

#[test]
fn interactive_rebase_reorders_rewords_fixes_up_and_drops() {
    let fx = Fixture::new();
    let ids = letters(&fx, &["a", "b", "c", "d"]);
    let (b, h) = fx.open("r");

    let commits = b.rebase_commits(&h, &ids[0], 10).unwrap();
    let names: Vec<&str> = commits.iter().map(|c| c.summary.summary.as_str()).collect();
    assert_eq!(names, ["d", "c", "b", "a"], "dal più recente, base inclusa");
    assert!(commits.iter().all(|c| !c.is_merge));

    // In ordine di applicazione: a con un messaggio nuovo su più righe, c prima di b, b unito a c, d tolto.
    let steps = [
        step(
            ids[0],
            RebaseAction::Reword("A riscritto\n\nCorpo del messaggio".into()),
        ),
        step(ids[2], RebaseAction::Pick),
        step(ids[1], RebaseAction::Fixup),
        step(ids[3], RebaseAction::Drop),
    ];
    assert_eq!(
        b.rebase_interactive(&h, &ids[0], &steps).unwrap(),
        Integration::Done
    );
    assert_eq!(subjects_since(&fx, "r", "base"), ["A riscritto", "c"]);
    assert_eq!(
        fx.git("r", &["log", "-1", "--format=%B", "HEAD~1"]).trim_end(),
        "A riscritto\n\nCorpo del messaggio"
    );
    let files = fx.git("r", &["ls-files"]);
    assert!(
        files.contains("b.txt") && files.contains("c.txt"),
        "fixup: b resta, dentro c"
    );
    assert!(!files.contains("d.txt"), "drop: d e le sue modifiche spariscono");
    assert_eq!(
        fx.git("r", &["show", "--stat", "--format=", "HEAD"])
            .matches(".txt")
            .count(),
        2
    );
    assert_eq!(b.status(&h).unwrap().in_progress, None);
    assert_eq!(porcelain(&fx, "r"), "");
}

#[test]
fn interactive_rebase_from_the_root_commit() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    let root = fx.commit_all("r", "primo");
    fx.write("r/b.txt", "b\n");
    let second = fx.commit_all("r", "secondo");
    let (b, h) = fx.open("r");
    let steps = [
        step(root, RebaseAction::Reword("Radice".into())),
        step(second, RebaseAction::Squash),
    ];
    assert_eq!(
        b.rebase_interactive(&h, &root, &steps).unwrap(),
        Integration::Done
    );
    assert_eq!(fx.git("r", &["log", "--format=%s"]).trim(), "Radice");
    assert_eq!(fx.git("r", &["ls-files"]), "a.txt\nb.txt\n");
}

#[test]
fn invalid_plans_are_refused_without_touching_the_branch() {
    let fx = Fixture::new();
    let ids = letters(&fx, &["a", "b", "c"]);
    let (b, h) = fx.open("r");
    let head = fx.rev("r", "HEAD");

    let squash_first = [
        step(ids[0], RebaseAction::Squash),
        step(ids[1], RebaseAction::Pick),
    ];
    assert!(b.rebase_interactive(&h, &ids[0], &squash_first).is_err());
    let empty_reword = [step(ids[0], RebaseAction::Reword("  \n".into()))];
    assert!(b.rebase_interactive(&h, &ids[0], &empty_reword).is_err());
    assert_eq!(fx.rev("r", "HEAD"), head);
    assert_eq!(b.status(&h).unwrap().in_progress, None);

    assert!(b.rebase_commits(&h, &ids[0], 2).is_err(), "più commit del limite");
    fx.git("r", &["switch", "-q", "-c", "altro", "base"]);
    fx.write("r/x.txt", "x\n");
    let other = fx.commit_all("r", "x");
    fx.git("r", &["switch", "-q", "main"]);
    assert!(
        b.rebase_commits(&h, &other, 10).is_err(),
        "base non antenata di HEAD"
    );
}

#[test]
fn interactive_rebase_conflict_stops_and_abort_restores() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/f.txt", "1\n");
    let base = fx.commit_all("r", "base");
    fx.write("r/f.txt", "2\n");
    let x = fx.commit_all("r", "x");
    fx.write("r/f.txt", "3\n");
    let y = fx.commit_all("r", "y");
    let (b, h) = fx.open("r");

    // y prima di x: y cambia "2" in "3" ma trova "1".
    let steps = [step(y, RebaseAction::Pick), step(x, RebaseAction::Pick)];
    assert_eq!(
        b.rebase_interactive(&h, &x, &steps).unwrap(),
        Integration::Conflicts
    );
    assert_eq!(b.status(&h).unwrap().in_progress, Some(InProgress::Rebase));
    b.sequence(&h, InProgress::Rebase, Sequence::Abort).unwrap();
    assert_eq!(b.status(&h).unwrap().in_progress, None);
    assert_eq!(fx.rev("r", "HEAD"), y);
    assert_eq!(fx.rev("r", "HEAD~2"), base);
}

#[test]
fn branch_reflog_gives_the_previous_tip_for_undo() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/f.txt", "1\n");
    let c1 = fx.commit_all("r", "uno");
    fx.write("r/f.txt", "2\n");
    let c2 = fx.commit_all("r", "due");
    let (b, h) = fx.open("r");
    let last = |b: &dyn GitBackend| b.reflog(&h, "refs/heads/main", 1).unwrap().remove(0);

    let e = last(&b);
    assert_eq!((e.action(), e.id, e.previous), ("commit", c2, Some(c1)));

    fx.git("r", &["commit", "-q", "--amend", "-m", "due bis"]);
    let e = last(&b);
    assert_eq!((e.action(), e.previous), ("commit (amend)", Some(c2)));

    // Rebase su un altro branch: una voce sola nel reflog del branch, con la punta di prima.
    let before = fx.rev("r", "HEAD");
    fx.git("r", &["switch", "-q", "-c", "altro", &c1.to_string()]);
    fx.write("r/g.txt", "g\n");
    fx.commit_all("r", "g");
    fx.git("r", &["switch", "-q", "main"]);
    assert_eq!(b.rebase(&h, "altro").unwrap(), Integration::Done);
    let e = last(&b);
    assert!(e.action().starts_with("rebase"), "{}", e.message);
    assert_eq!(e.previous, Some(before));

    // Annulla: reset (keep) alla punta precedente.
    b.reset(&h, &before.to_string(), ResetMode::Keep).unwrap();
    assert_eq!(fx.rev("r", "HEAD"), before);
    let all = b.reflog(&h, "refs/heads/main", 100).unwrap();
    assert!(all.len() >= 4 && all.windows(2).all(|w| w[0].previous == Some(w[1].id)));
    assert!(b.reflog(&h, "refs/heads/manca", 10).unwrap().is_empty());
}
