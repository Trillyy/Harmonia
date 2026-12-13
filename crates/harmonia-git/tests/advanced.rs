//! Merge, rebase, cherry-pick, revert con conflitti; stash; history di un file e blame. Stato verificato con git.

#![allow(clippy::unwrap_used)]

mod fixture;

use fixture::Fixture;
use harmonia_core::repo::{Cancel, GitPath, InProgress, Integration, Sequence};
use harmonia_git::GitBackend;

fn gp(p: &str) -> GitPath {
    GitPath::new(p.as_bytes().to_vec())
}

/// `main` e `other` modificano la stessa riga di f.txt (conflitto) e file diversi (nessun conflitto).
fn diverging(fx: &Fixture) {
    fx.init("r");
    fx.write("r/f.txt", "base\n");
    fx.commit_all("r", "base");
    fx.git("r", &["switch", "-q", "-c", "other"]);
    fx.write("r/f.txt", "loro\n");
    fx.write("r/solo-loro.txt", "x\n");
    fx.commit_all("r", "other");
    fx.git("r", &["switch", "-q", "main"]);
    fx.write("r/f.txt", "nostra\n");
    fx.commit_all("r", "main");
}

fn read(fx: &Fixture, p: &str) -> String {
    std::fs::read_to_string(fx.path(p)).unwrap()
}

#[test]
fn merge_conflict_resolve_and_continue_or_abort() {
    let fx = Fixture::new();
    diverging(&fx);
    let (b, h) = fx.open("r");
    let before = fx.rev("r", "HEAD");

    assert_eq!(b.merge(&h, "other", false).unwrap(), Integration::Conflicts);
    let st = b.status(&h).unwrap();
    assert_eq!((st.in_progress, st.conflicts()), (Some(InProgress::Merge), 1));
    // Annulla: tutto torna come prima.
    assert_eq!(
        b.sequence(&h, InProgress::Merge, Sequence::Abort).unwrap(),
        Integration::Done
    );
    assert_eq!(fx.rev("r", "HEAD"), before);
    assert_eq!(read(&fx, "r/f.txt"), "nostra\n");
    assert!(b.status(&h).unwrap().in_progress.is_none());

    // Di nuovo, poi si risolve con la versione nostra e si continua: commit di merge.
    assert_eq!(b.merge(&h, "other", false).unwrap(), Integration::Conflicts);
    b.take_side(&h, &[gp("f.txt")], true).unwrap();
    assert_eq!(b.status(&h).unwrap().conflicts(), 0);
    assert_eq!(
        b.sequence(&h, InProgress::Merge, Sequence::Continue).unwrap(),
        Integration::Done
    );
    assert_eq!(read(&fx, "r/f.txt"), "nostra\n");
    assert!(
        fx.path("r/solo-loro.txt").exists(),
        "le modifiche senza conflitto arrivano"
    );
    assert_eq!(
        fx.git("r", &["rev-list", "--merges", "--count", "HEAD"]).trim(),
        "1"
    );
    assert!(
        b.sequence(&h, InProgress::Merge, Sequence::Skip).is_err(),
        "un merge non si salta"
    );
}

#[test]
fn clean_merge_rebase_cherry_pick_revert() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    fx.commit_all("r", "base");
    fx.git("r", &["switch", "-q", "-c", "feature"]);
    fx.write("r/b.txt", "b\n");
    let feature = fx.commit_all("r", "feature b");
    fx.git("r", &["switch", "-q", "main"]);
    fx.write("r/c.txt", "c\n");
    fx.commit_all("r", "main c");
    let (b, h) = fx.open("r");

    // Rebase di feature su main: storia lineare.
    fx.git("r", &["switch", "-q", "feature"]);
    assert_eq!(b.rebase(&h, "main").unwrap(), Integration::Done);
    assert_eq!(fx.rev("r", "HEAD~1"), fx.rev("r", "main"));
    assert_ne!(fx.rev("r", "HEAD"), feature, "il commit è stato riscritto");

    // Merge con commit di merge (--no-ff) di feature in main.
    fx.git("r", &["switch", "-q", "main"]);
    assert_eq!(b.merge(&h, "feature", true).unwrap(), Integration::Done);
    assert_eq!(
        fx.git("r", &["rev-list", "--merges", "--count", "HEAD"]).trim(),
        "1"
    );
    assert!(fx.path("r/b.txt").exists());

    // Revert del commit di feature, poi cherry-pick dello stesso commit: il file torna.
    let b_commit = fx.rev("r", "feature");
    assert_eq!(b.revert(&h, &b_commit).unwrap(), Integration::Done);
    assert!(
        !fx.path("r/b.txt").exists(),
        "revert annulla le modifiche del commit"
    );
    assert_eq!(b.cherry_pick(&h, &b_commit).unwrap(), Integration::Done);
    assert!(fx.path("r/b.txt").exists());

    assert!(
        b.merge(&h, "non-esiste", false).is_err(),
        "errore vero, non conflitto"
    );
}

#[test]
fn rebase_and_cherry_pick_conflicts() {
    let fx = Fixture::new();
    diverging(&fx);
    let (b, h) = fx.open("r");
    fx.git("r", &["switch", "-q", "other"]);
    let other_before = fx.rev("r", "HEAD");

    assert_eq!(b.rebase(&h, "main").unwrap(), Integration::Conflicts);
    assert_eq!(b.status(&h).unwrap().in_progress, Some(InProgress::Rebase));
    assert_eq!(
        b.sequence(&h, InProgress::Rebase, Sequence::Abort).unwrap(),
        Integration::Done
    );
    assert_eq!(
        fx.rev("r", "HEAD"),
        other_before,
        "abort del rebase: branch intatto"
    );

    // Rebase con conflitto risolto prendendo la loro versione (il commit di other), poi continua.
    assert_eq!(b.rebase(&h, "main").unwrap(), Integration::Conflicts);
    b.take_side(&h, &[gp("f.txt")], false).unwrap();
    assert_eq!(
        b.sequence(&h, InProgress::Rebase, Sequence::Continue).unwrap(),
        Integration::Done
    );
    assert_eq!(fx.rev("r", "HEAD~1"), fx.rev("r", "main"));
    assert_eq!(read(&fx, "r/f.txt"), "loro\n");

    // Cherry-pick in conflitto, poi saltato.
    fx.git("r", &["switch", "-q", "main"]);
    fx.write("r/f.txt", "ancora diversa\n");
    fx.commit_all("r", "main 2");
    let conflicting = fx.rev("r", "other");
    assert_eq!(b.cherry_pick(&h, &conflicting).unwrap(), Integration::Conflicts);
    assert_eq!(b.status(&h).unwrap().in_progress, Some(InProgress::CherryPick));
    b.sequence(&h, InProgress::CherryPick, Sequence::Skip).unwrap();
    assert!(b.status(&h).unwrap().in_progress.is_none());
}

#[test]
fn stash_partial_untracked_apply_pop_drop() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    fx.write("r/b.txt", "b\n");
    fx.commit_all("r", "base");
    let (b, h) = fx.open("r");

    // Stash parziale: solo a.txt; b.txt resta modificato.
    fx.write("r/a.txt", "a2\n");
    fx.write("r/b.txt", "b2\n");
    b.stash_push(&h, Some("solo a"), &[gp("a.txt")], false).unwrap();
    assert_eq!(read(&fx, "r/a.txt"), "a\n");
    assert_eq!(read(&fx, "r/b.txt"), "b2\n");

    // Con i non tracciati.
    fx.write("r/nuovo.txt", "n\n");
    b.stash_push(&h, Some("resto"), &[], true).unwrap();
    assert!(!fx.path("r/nuovo.txt").exists());
    assert_eq!(read(&fx, "r/b.txt"), "b\n");
    let refs = b.refs(&h).unwrap();
    assert_eq!(refs.stashes.len(), 2);
    assert!(refs.stashes[0].message.contains("resto") && refs.stashes[1].message.contains("solo a"));

    // Pop del più recente; apply del secondo (resta nella lista); drop.
    assert_eq!(b.stash_apply(&h, 0, true).unwrap(), Integration::Done);
    assert!(fx.path("r/nuovo.txt").exists());
    assert_eq!(b.refs(&h).unwrap().stashes.len(), 1);
    assert_eq!(b.stash_apply(&h, 0, false).unwrap(), Integration::Done);
    assert_eq!(read(&fx, "r/a.txt"), "a2\n");
    assert_eq!(b.refs(&h).unwrap().stashes.len(), 1, "apply non elimina");
    b.stash_drop(&h, 0).unwrap();
    assert!(b.refs(&h).unwrap().stashes.is_empty());
}

#[test]
fn stash_pop_with_conflict_keeps_the_stash() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "base\n");
    fx.commit_all("r", "base");
    let (b, h) = fx.open("r");
    fx.write("r/a.txt", "stash\n");
    b.stash_push(&h, None, &[], false).unwrap();
    fx.write("r/a.txt", "committato\n");
    fx.commit_all("r", "diverso");
    assert_eq!(b.stash_apply(&h, 0, true).unwrap(), Integration::Conflicts);
    assert_eq!(
        b.refs(&h).unwrap().stashes.len(),
        1,
        "con conflitti lo stash non viene eliminato"
    );
}

#[test]
fn file_history_follows_renames_and_blame_attributes_lines() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/old.txt", "uno\ndue\ntre\nquattro\ncinque\n");
    let first = fx.commit_all("r", "crea");
    fx.git("r", &["mv", "old.txt", "new.txt"]);
    fx.commit_all("r", "rinomina");
    fx.write("r/new.txt", "uno\nDUE\ntre\nquattro\ncinque\n");
    let second = fx.commit_all("r", "modifica");
    fx.write("r/altro.txt", "x\n");
    fx.commit_all("r", "non tocca il file");
    let (b, h) = fx.open("r");

    let history = b.file_history(&h, &gp("new.txt"), None, 100).unwrap();
    let summaries: Vec<&str> = history.iter().map(|c| c.commit.summary.as_str()).collect();
    assert_eq!(summaries, ["modifica", "rinomina", "crea"]);
    assert_eq!(
        history[2].path.display(),
        "old.txt",
        "percorso del file nel commit, prima del rename"
    );

    let blame = b.blame(&h, &gp("new.txt"), None, &Cancel::default()).unwrap();
    assert_eq!(blame.len(), 5);
    assert_eq!(blame[1].commit, second);
    assert_eq!(blame[1].text, "DUE");
    assert_eq!(
        blame[0].commit, first,
        "le righe invariate restano al commit che le ha create (anche dopo il rename)"
    );
    assert_eq!(
        (blame[0].author.as_str(), blame[0].summary.as_str()),
        ("Ada", "crea")
    );
}

#[test]
fn bisect_finds_the_first_bad_commit_and_ends_where_it_started() {
    use harmonia_core::repo::{BisectMark, BisectStep};
    let fx = Fixture::new();
    fx.init("r");
    let mut ids = Vec::new();
    for i in 0..8 {
        fx.write("r/f.txt", if i >= 5 { "bug\n" } else { "ok\n" });
        fx.write(&format!("r/n{i}.txt"), "x\n");
        ids.push(fx.commit_all("r", &format!("c{i}")));
    }
    let (b, h) = fx.open("r");

    let mut step = b.bisect_start(&h, "HEAD", &ids[0].to_string()).unwrap();
    assert_eq!(b.status(&h).unwrap().in_progress, Some(InProgress::Bisect));
    let mut steps = 0;
    while let BisectStep::Testing { commit, .. } = step {
        assert_eq!(fx.rev("r", "HEAD"), commit, "il commit in prova è HEAD");
        let mark = if read(&fx, "r/f.txt") == "bug\n" {
            BisectMark::Bad
        } else {
            BisectMark::Good
        };
        step = b.bisect_mark(&h, mark, None).unwrap();
        steps += 1;
        assert!(steps <= 4, "8 commit: al più 3 passi");
    }
    assert_eq!(step, BisectStep::Found(ids[5]));

    b.sequence(&h, InProgress::Bisect, Sequence::Abort).unwrap();
    assert_eq!(b.status(&h).unwrap().in_progress, None);
    assert_eq!(fx.git("r", &["branch", "--show-current"]).trim(), "main");
    assert_eq!(fx.rev("r", "HEAD"), ids[7]);

    // Giudizio su un commit esplicito e skip: il bisect continua.
    let first = b.bisect_start(&h, "HEAD", &ids[0].to_string()).unwrap();
    assert!(matches!(first, BisectStep::Testing { remaining: 1.., .. }));
    let after_skip = b.bisect_mark(&h, BisectMark::Skip, None).unwrap();
    assert!(matches!(after_skip, BisectStep::Testing { .. }));
    let found = b
        .bisect_mark(&h, BisectMark::Good, Some(&ids[6].to_string()))
        .unwrap();
    assert_eq!(found, BisectStep::Found(ids[7]));
    b.sequence(&h, InProgress::Bisect, Sequence::Abort).unwrap();
}

#[test]
fn patches_export_and_apply_as_commit_diff_or_conflict() {
    let fx = Fixture::new();
    fx.init("a");
    fx.write("a/f.txt", "uno\n");
    fx.commit_all("a", "base");
    fx.clone("a", "b");
    fx.write("a/f.txt", "uno\ndue\n");
    let c = fx.commit_all("a", "aggiunge due");
    let (ba, ha) = fx.open("a");
    let (bb, hb) = fx.open("b");

    let patch = ba.format_patch(&ha, &c).unwrap();
    assert!(patch.starts_with("From ") && patch.contains("Subject: [PATCH] aggiunge due"));
    let file = fx.path("una patch.patch");
    std::fs::write(&file, &patch).unwrap();
    assert_eq!(bb.apply_patch_file(&hb, &file).unwrap(), Integration::Done);
    assert_eq!(
        fx.git("b", &["log", "-1", "--format=%s|%an"]).trim(),
        "aggiunge due|Ada",
        "formato email: commit con messaggio e autore originali"
    );

    // Diff semplice: cambia solo i file.
    fx.git("b", &["reset", "-q", "--hard", "HEAD~1"]);
    let diff = fx.path("d.diff");
    std::fs::write(&diff, fx.git("a", &["diff", "HEAD~1", "HEAD"])).unwrap();
    assert_eq!(bb.apply_patch_file(&hb, &diff).unwrap(), Integration::Done);
    assert_eq!(read(&fx, "b/f.txt"), "uno\ndue\n");
    assert_eq!(fx.git("b", &["log", "-1", "--format=%s"]).trim(), "base");
    assert!(
        bb.apply_patch_file(&hb, &diff).is_err(),
        "già applicato: errore, nessuna modifica"
    );

    // Conflitto: `git am` resta in corso, si può annullare.
    fx.git("b", &["checkout", "-q", "--", "."]);
    fx.write("b/f.txt", "uno\naltro\n");
    fx.commit_all("b", "diverso");
    let before = fx.rev("b", "HEAD");
    assert_eq!(bb.apply_patch_file(&hb, &file).unwrap(), Integration::Conflicts);
    assert_eq!(
        bb.status(&hb).unwrap().in_progress,
        Some(InProgress::ApplyMailbox)
    );
    bb.sequence(&hb, InProgress::ApplyMailbox, Sequence::Abort)
        .unwrap();
    assert_eq!(bb.status(&hb).unwrap().in_progress, None);
    assert_eq!(fx.rev("b", "HEAD"), before);
}
