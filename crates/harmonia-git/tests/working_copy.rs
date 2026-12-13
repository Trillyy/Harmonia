//! Scritture sulla working copy: stage/unstage/discard di file, hunk e singole righe, commit, branch.
//! Ogni verifica legge lo stato risultante con git stesso (`git show :file` per l'index, il file per la working tree).

#![allow(clippy::unwrap_used)]

mod fixture;

use std::collections::BTreeSet;

use fixture::Fixture;
use harmonia_core::diff::LineKind;
use harmonia_core::patch::{Direction, FilePatch, HunkSelection};
use harmonia_core::repo::{CommitOptions, GitPath, PatchTarget};
use harmonia_git::{GitBackend, GitError, Net};

fn gp(p: &str) -> GitPath {
    GitPath::new(p.as_bytes().to_vec())
}

fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("riga {i}\n")).collect()
}

/// Indici (in `hunk.lines`) delle righe modificate il cui testo contiene `needle`.
fn pick(patch: &FilePatch, hunk: usize, needle: &str) -> BTreeSet<usize> {
    patch.hunks[hunk]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind != LineKind::Context && String::from_utf8_lossy(&l.content).contains(needle))
        .map(|(i, _)| i)
        .collect()
}

fn index_content(fx: &Fixture, repo: &str, path: &str) -> String {
    fx.git(repo, &["show", &format!(":{path}")])
}

/// Repo con `doc.txt` di 12 righe committato e poi modificato in tre punti dello stesso blocco.
fn modified_repo(fx: &Fixture) {
    fx.init("r");
    fx.write("r/doc.txt", &lines(12));
    fx.commit_all("r", "base");
    let changed = lines(12)
        .replace("riga 3\n", "riga TRE\n")
        .replace("riga 5\n", "riga CINQUE\n")
        .replace("riga 8\n", "riga 8\nriga nuova\n");
    fx.write("r/doc.txt", &changed);
}

#[test]
fn stage_unstage_and_discard_single_lines() {
    let fx = Fixture::new();
    modified_repo(&fx);
    let (b, h) = fx.open("r");
    let doc = gp("doc.txt");

    // Stage solo della modifica a riga 3.
    let unstaged = b.working_patch(&h, &doc, false, false).unwrap();
    assert_eq!(
        unstaged.hunks.len(),
        1,
        "le tre modifiche sono vicine: un solo blocco"
    );
    let sel = vec![(
        0,
        HunkSelection::Lines(
            pick(&unstaged, 0, "3")
                .union(&pick(&unstaged, 0, "TRE"))
                .copied()
                .collect(),
        ),
    )];
    let patch = unstaged.select(&sel, Direction::Forward).unwrap();
    b.apply_patch(&h, patch, PatchTarget::Stage).unwrap();
    assert_eq!(
        index_content(&fx, "r", "doc.txt"),
        lines(12).replace("riga 3\n", "riga TRE\n")
    );

    // Ora stage anche della riga aggiunta, poi unstage della sola riga 3.
    let unstaged = b.working_patch(&h, &doc, false, false).unwrap();
    let sel = vec![(0, HunkSelection::Lines(pick(&unstaged, 0, "nuova")))];
    b.apply_patch(
        &h,
        unstaged.select(&sel, Direction::Forward).unwrap(),
        PatchTarget::Stage,
    )
    .unwrap();
    let staged = b.working_patch(&h, &doc, true, false).unwrap();
    let sel = vec![(
        0,
        HunkSelection::Lines(
            pick(&staged, 0, "3")
                .union(&pick(&staged, 0, "TRE"))
                .copied()
                .collect(),
        ),
    )];
    b.apply_patch(
        &h,
        staged.select(&sel, Direction::Reverse).unwrap(),
        PatchTarget::Unstage,
    )
    .unwrap();
    assert_eq!(
        index_content(&fx, "r", "doc.txt"),
        lines(12).replace("riga 8\n", "riga 8\nriga nuova\n")
    );

    // Discard della sola modifica a riga 5 nel file: le altre restano.
    let unstaged = b.working_patch(&h, &doc, false, false).unwrap();
    let hunk = unstaged
        .hunks
        .iter()
        .position(|h| h.lines.iter().any(|l| l.content == b"riga CINQUE"))
        .unwrap();
    let sel = vec![(
        hunk,
        HunkSelection::Lines(
            pick(&unstaged, hunk, "5")
                .union(&pick(&unstaged, hunk, "CINQUE"))
                .copied()
                .collect(),
        ),
    )];
    b.apply_patch(
        &h,
        unstaged.select(&sel, Direction::Reverse).unwrap(),
        PatchTarget::Discard,
    )
    .unwrap();
    let file = std::fs::read_to_string(fx.path("r/doc.txt")).unwrap();
    assert_eq!(
        file,
        lines(12)
            .replace("riga 3\n", "riga TRE\n")
            .replace("riga 8\n", "riga 8\nriga nuova\n")
    );
}

#[test]
fn whole_hunks_across_several_blocks() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/doc.txt", &lines(40));
    fx.commit_all("r", "base");
    fx.write(
        "r/doc.txt",
        &lines(40)
            .replace("riga 2\n", "")
            .replace("riga 20\n", "riga 20\nx\ny\n")
            .replace("riga 38\n", "Z\n"),
    );
    let (b, h) = fx.open("r");
    let unstaged = b.working_patch(&h, &gp("doc.txt"), false, false).unwrap();
    assert_eq!(unstaged.hunks.len(), 3);
    // Stage del secondo e del terzo blocco: le posizioni dei blocchi successivi devono restare coerenti.
    let patch = unstaged
        .select(
            &[(1, HunkSelection::All), (2, HunkSelection::All)],
            Direction::Forward,
        )
        .unwrap();
    b.apply_patch(&h, patch, PatchTarget::Stage).unwrap();
    assert_eq!(
        index_content(&fx, "r", "doc.txt"),
        lines(40)
            .replace("riga 20\n", "riga 20\nx\ny\n")
            .replace("riga 38\n", "Z\n")
    );
    // Unstage del solo terzo blocco dal diff in stage.
    let staged = b.working_patch(&h, &gp("doc.txt"), true, false).unwrap();
    let patch = staged
        .select(&[(1, HunkSelection::All)], Direction::Reverse)
        .unwrap();
    b.apply_patch(&h, patch, PatchTarget::Unstage).unwrap();
    assert_eq!(
        index_content(&fx, "r", "doc.txt"),
        lines(40).replace("riga 20\n", "riga 20\nx\ny\n")
    );
}

#[test]
fn crlf_worktree_with_autocrlf() {
    let fx = Fixture::new();
    fx.init("r");
    fx.git("r", &["config", "core.autocrlf", "true"]);
    fx.write("r/win.txt", &lines(6).replace('\n', "\r\n"));
    fx.commit_all("r", "base");
    fx.write(
        "r/win.txt",
        &lines(6)
            .replace("riga 2\n", "DUE\n")
            .replace("riga 5\n", "CINQUE\n")
            .replace('\n', "\r\n"),
    );
    let (b, h) = fx.open("r");
    let unstaged = b.working_patch(&h, &gp("win.txt"), false, false).unwrap();
    let sel = vec![(
        0,
        HunkSelection::Lines(
            pick(&unstaged, 0, "2")
                .union(&pick(&unstaged, 0, "DUE"))
                .copied()
                .collect(),
        ),
    )];
    b.apply_patch(
        &h,
        unstaged.select(&sel, Direction::Forward).unwrap(),
        PatchTarget::Stage,
    )
    .unwrap();
    // Nell'index le righe restano LF.
    assert_eq!(
        index_content(&fx, "r", "win.txt"),
        lines(6).replace("riga 2\n", "DUE\n")
    );
    // Discard dell'altra modifica: il file resta CRLF.
    let unstaged = b.working_patch(&h, &gp("win.txt"), false, false).unwrap();
    b.apply_patch(
        &h,
        unstaged
            .select(&[(0, HunkSelection::All)], Direction::Reverse)
            .unwrap(),
        PatchTarget::Discard,
    )
    .unwrap();
    let file = std::fs::read_to_string(fx.path("r/win.txt")).unwrap();
    assert_eq!(file, lines(6).replace("riga 2\n", "DUE\n").replace('\n', "\r\n"));
}

#[test]
fn missing_final_newline_and_partial_new_or_deleted_files() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/end.txt", "a\nb");
    fx.write("r/gone.txt", "uno\ndue\ntre\n");
    fx.commit_all("r", "base");
    fx.write("r/end.txt", "a\nb\nc\n");
    std::fs::remove_file(fx.path("r/gone.txt")).unwrap();
    fx.write("r/new.txt", "x\ny\nz");
    let (b, h) = fx.open("r");

    let end = b.working_patch(&h, &gp("end.txt"), false, false).unwrap();
    b.apply_patch(
        &h,
        end.select(&[(0, HunkSelection::All)], Direction::Forward)
            .unwrap(),
        PatchTarget::Stage,
    )
    .unwrap();
    assert_eq!(index_content(&fx, "r", "end.txt"), "a\nb\nc\n");

    // Stage di una sola riga di un file nuovo (non tracciato): nell'index entra solo quella.
    let new = b.working_patch(&h, &gp("new.txt"), false, true).unwrap();
    let sel = vec![(0, HunkSelection::Lines(pick(&new, 0, "y")))];
    b.apply_patch(
        &h,
        new.select(&sel, Direction::Forward).unwrap(),
        PatchTarget::Stage,
    )
    .unwrap();
    assert_eq!(index_content(&fx, "r", "new.txt"), "y\n");

    // Stage di parte di una cancellazione: il file resta nell'index con le righe non scelte.
    let gone = b.working_patch(&h, &gp("gone.txt"), false, false).unwrap();
    let sel = vec![(0, HunkSelection::Lines(pick(&gone, 0, "due")))];
    b.apply_patch(
        &h,
        gone.select(&sel, Direction::Forward).unwrap(),
        PatchTarget::Stage,
    )
    .unwrap();
    assert_eq!(index_content(&fx, "r", "gone.txt"), "uno\ntre\n");
}

#[test]
fn file_level_operations_with_special_names() {
    let fx = Fixture::new();
    fx.init("r");
    let (b, h) = fx.open("r");
    // Repo senza commit: unstage deve togliere le voci dall'index.
    fx.write("r/[a]+(b).txt", "glob\n");
    fx.write("r/a.txt", "non deve essere toccato\n");
    b.stage(&h, &[gp("[a]+(b).txt")]).unwrap();
    let staged = fx.git("r", &["diff", "--cached", "--name-only"]);
    assert_eq!(staged.trim(), "[a]+(b).txt", "il nome non è un pattern");
    b.unstage(&h, &[gp("[a]+(b).txt")]).unwrap();
    assert!(
        fx.git("r", &["diff", "--cached", "--name-only"])
            .trim()
            .is_empty()
    );

    b.stage(&h, &[gp("[a]+(b).txt"), gp("a.txt")]).unwrap();
    b.create_commit(&h, "#123 primo commit\n\ncorpo", CommitOptions::default())
        .unwrap();
    assert_eq!(
        fx.git("r", &["log", "-1", "--format=%B"]).trim(),
        "#123 primo commit\n\ncorpo",
        "righe con # conservate"
    );

    // Modifica + discard; cancellazione + stage; file e cartelle non tracciati + rimozione.
    fx.write("r/a.txt", "modificato\n");
    b.discard(&h, &[gp("a.txt")]).unwrap();
    assert_eq!(
        std::fs::read_to_string(fx.path("r/a.txt")).unwrap(),
        "non deve essere toccato\n"
    );
    std::fs::remove_file(fx.path("r/[a]+(b).txt")).unwrap();
    b.stage(&h, &[gp("[a]+(b).txt")]).unwrap();
    assert_eq!(
        fx.git("r", &["diff", "--cached", "--name-status"]).trim(),
        "D\t[a]+(b).txt"
    );
    fx.write("r/tmp/x.txt", "x\n");
    fx.write("r/loose.txt", "y\n");
    fx.write("r/.gitignore", "*.log\n");
    fx.write("r/keep.log", "ignorato: non va cancellato\n");
    b.remove_untracked(&h, &[gp("tmp"), gp("loose.txt"), gp("keep.log")])
        .unwrap();
    assert!(!fx.path("r/tmp").exists() && !fx.path("r/loose.txt").exists());
    assert!(
        fx.path("r/keep.log").exists(),
        "i file ignorati non si cancellano"
    );
}

#[test]
fn commit_amend_signoff_and_message() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    fx.commit_all("r", "primo");
    let (b, h) = fx.open("r");
    fx.write("r/a.txt", "b\n");
    b.stage(&h, &[gp("a.txt")]).unwrap();
    b.create_commit(
        &h,
        "secondo",
        CommitOptions {
            amend: false,
            signoff: true,
        },
    )
    .unwrap();
    let head = fx.rev("r", "HEAD");
    assert!(
        b.commit_message(&h, &head).unwrap().contains("Signed-off-by: "),
        "il backend usa l'identità configurata in git (non quella della fixture)"
    );
    b.create_commit(
        &h,
        "secondo, corretto",
        CommitOptions {
            amend: true,
            signoff: false,
        },
    )
    .unwrap();
    assert_eq!(
        fx.git("r", &["rev-list", "--count", "HEAD"]).trim(),
        "2",
        "amend non aggiunge commit"
    );
    assert_eq!(
        fx.git("r", &["log", "-1", "--format=%s"]).trim(),
        "secondo, corretto"
    );
    // Niente in stage: git rifiuta e l'errore arriva all'utente.
    assert!(matches!(
        b.create_commit(&h, "vuoto", CommitOptions::default()),
        Err(GitError::Command(_))
    ));
}

#[test]
fn branch_lifecycle() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    fx.commit_all("r", "base");
    let (b, h) = fx.open("r");
    b.create_branch(&h, "feature/x", None, true).unwrap();
    assert_eq!(fx.git("r", &["branch", "--show-current"]).trim(), "feature/x");
    fx.write("r/b.txt", "b\n");
    fx.commit_all("r", "lavoro");
    b.checkout(&h, "main").unwrap();
    b.rename_branch(&h, "feature/x", "feature/y").unwrap();
    // Non unito: senza force git rifiuta, con force elimina.
    assert!(b.delete_branch(&h, "feature/y", false).is_err());
    b.delete_branch(&h, "feature/y", true).unwrap();
    assert!(fx.git("r", &["branch", "--list", "feature/*"]).trim().is_empty());
    b.create_branch(&h, "da-base", Some("main"), false).unwrap();
    assert_eq!(
        fx.git("r", &["branch", "--show-current"]).trim(),
        "main",
        "senza checkout resta su main"
    );
}

/// Remote bare con `main` e due clone (`work`, `other`) allineati.
fn remote_setup(fx: &Fixture) {
    fx.git("", &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    fx.clone("remote.git", "work");
    fx.write("work/a.txt", "a\n");
    fx.commit_all("work", "init");
    fx.git("work", &["push", "-q", "origin", "main"]);
    fx.clone("remote.git", "other");
}

fn publish_from_other(fx: &Fixture, file: &str, msg: &str) {
    fx.write(&format!("other/{file}"), &format!("{msg}\n"));
    fx.commit_all("other", msg);
    fx.git("other", &["push", "-q", "origin", "main"]);
}

#[test]
fn pull_modes() {
    use harmonia_core::repo::{Cancel, PullMode, PullOptions};
    use std::time::Duration;
    let (t, c) = (Duration::from_secs(60), Cancel::default());
    let fx = Fixture::new();
    remote_setup(&fx);
    let (b, h) = fx.open("work");

    publish_from_other(&fx, "r1.txt", "remoto 1");
    b.pull(
        &h,
        &PullOptions::upstream(PullMode::FastForwardOnly),
        &mut Net::new(t, &c, &mut |_| {}),
    )
    .unwrap();
    assert_eq!(fx.rev("work", "HEAD"), fx.rev("other", "HEAD"), "fast-forward");

    // Storie divergenti: ff-only rifiuta senza toccare nulla.
    publish_from_other(&fx, "r2.txt", "remoto 2");
    fx.write("work/l.txt", "locale\n");
    let local = fx.commit_all("work", "locale");
    assert!(
        b.pull(
            &h,
            &PullOptions::upstream(PullMode::FastForwardOnly),
            &mut Net::new(t, &c, &mut |_| {})
        )
        .is_err()
    );
    assert_eq!(fx.rev("work", "HEAD"), local, "ff-only fallito: HEAD invariato");

    // Rebase: storia lineare, il commit locale sopra quello remoto.
    b.pull(
        &h,
        &PullOptions::upstream(PullMode::Rebase),
        &mut Net::new(t, &c, &mut |_| {}),
    )
    .unwrap();
    assert_eq!(
        fx.git("work", &["rev-list", "--merges", "--count", "HEAD"])
            .trim(),
        "0"
    );
    assert_eq!(fx.rev("work", "HEAD~1"), fx.rev("other", "HEAD"));

    // Merge: commit di merge.
    fx.git("work", &["push", "-q", "origin", "main"]);
    fx.git("other", &["pull", "-q", "--ff-only"]);
    publish_from_other(&fx, "r3.txt", "remoto 3");
    fx.write("work/l2.txt", "locale 2\n");
    fx.commit_all("work", "locale 2");
    b.pull(
        &h,
        &PullOptions::upstream(PullMode::Merge),
        &mut Net::new(t, &c, &mut |_| {}),
    )
    .unwrap();
    assert_eq!(
        fx.git("work", &["rev-list", "--merges", "--count", "HEAD"])
            .trim(),
        "1"
    );
}

#[test]
fn push_upstream_rejection_and_force_with_lease() {
    use harmonia_core::repo::{Cancel, PushOptions, RemoteTarget};
    use std::time::Duration;
    let (t, c) = (Duration::from_secs(60), Cancel::default());
    let fx = Fixture::new();
    remote_setup(&fx);
    let (b, h) = fx.open("work");

    // Nuovo branch senza upstream: push con -u.
    b.create_branch(&h, "feature", None, true).unwrap();
    fx.write("work/f.txt", "f\n");
    fx.commit_all("work", "feature");
    let opts = PushOptions {
        force_with_lease: false,
        target: Some(RemoteTarget::new("origin", "feature")),
        set_upstream: true,
    };
    b.push(&h, &opts, &mut Net::new(t, &c, &mut |_| {})).unwrap();
    assert_eq!(
        fx.git("work", &["rev-parse", "--abbrev-ref", "feature@{upstream}"])
            .trim(),
        "origin/feature"
    );

    // Il remote è avanti: push normale rifiutato, con il messaggio di git.
    b.checkout(&h, "main").unwrap();
    publish_from_other(&fx, "r.txt", "remoto");
    fx.write("work/l.txt", "locale\n");
    let local = fx.commit_all("work", "locale");
    match b.push(&h, &PushOptions::default(), &mut Net::new(t, &c, &mut |_| {})) {
        Err(GitError::Command(msg)) => assert!(!msg.is_empty()),
        other => panic!("atteso rifiuto, ottenuto {other:?}"),
    }
    // Dopo un fetch, --force-with-lease sovrascrive il remote con la storia locale.
    fx.git("work", &["fetch", "-q"]);
    let force = PushOptions {
        force_with_lease: true,
        ..PushOptions::default()
    };
    b.push(&h, &force, &mut Net::new(t, &c, &mut |_| {})).unwrap();
    assert_eq!(
        fx.git("remote.git", &["rev-parse", "main"]).trim(),
        local.to_string()
    );
}

/// M7: remote multipli. Ogni scrittura si verifica con `git config` / `git remote`.
#[test]
fn remote_lifecycle() {
    let fx = Fixture::new();
    fx.git("", &["init", "-q", "--bare", "-b", "main", "up.git"]);
    fx.git("", &["init", "-q", "--bare", "-b", "main", "fork.git"]);
    fx.clone("up.git", "r");
    fx.write("r/a.txt", "a\n");
    fx.commit_all("r", "init");
    fx.git("r", &["push", "-q", "origin", "main"]);
    fx.git(
        "r",
        &[
            "push",
            "-q",
            fx.path("fork.git").to_str().unwrap(),
            "main:feature",
        ],
    );
    let (b, h) = fx.open("r");
    let fork = fx.path("fork.git").display().to_string();

    b.add_remote(&h, "fork", &fork).unwrap();
    assert!(b.add_remote(&h, "fork", &fork).is_err(), "nome già usato");
    assert!(b.branch_names(&h).unwrap().remotes.contains(&"fork".to_owned()));

    let summary = b
        .fetch_remote(
            &h,
            "fork",
            &mut Net::new(
                std::time::Duration::from_secs(60),
                &Default::default(),
                &mut |_| {},
            ),
        )
        .unwrap();
    assert!(!summary.is_empty(), "il fetch riporta i branch nuovi");
    assert!(
        b.branch_names(&h)
            .unwrap()
            .remote
            .contains(&"fork/feature".to_owned())
    );
    // Con due remote il checkout del branch remoto crea il locale che lo segue, senza ambiguità.
    // Il nome locale è scelto da chi fa il checkout e può differire da quello remoto.
    b.checkout_remote_branch(&h, "fork/feature", "fork-feature")
        .unwrap();
    assert_eq!(fx.git("r", &["branch", "--show-current"]).trim(), "fork-feature");
    assert_eq!(
        fx.git("r", &["rev-parse", "--abbrev-ref", "fork-feature@{upstream}"])
            .trim(),
        "fork/feature"
    );

    b.set_remote_url(&h, "fork", "https://example.com/push.git", true)
        .unwrap();
    assert_eq!(
        fx.git("r", &["remote", "get-url", "fork"]).trim(),
        fork,
        "fetch invariato"
    );
    assert_eq!(
        fx.git("r", &["remote", "get-url", "--push", "fork"]).trim(),
        "https://example.com/push.git"
    );
    b.set_remote_url(&h, "fork", "https://example.com/fetch.git", false)
        .unwrap();
    assert_eq!(
        fx.git("r", &["remote", "get-url", "fork"]).trim(),
        "https://example.com/fetch.git"
    );

    b.rename_remote(&h, "fork", "mio").unwrap();
    assert_eq!(fx.git("r", &["remote"]), "mio\norigin\n");
    assert_eq!(
        fx.git("r", &["rev-parse", "--abbrev-ref", "fork-feature@{upstream}"])
            .trim(),
        "mio/feature",
        "il tracking segue la rinomina"
    );

    b.remove_remote(&h, "mio").unwrap();
    assert_eq!(fx.git("r", &["remote"]), "origin\n");
    assert!(
        !b.branch_names(&h)
            .unwrap()
            .remote
            .iter()
            .any(|r| r.starts_with("mio/"))
    );
    assert!(b.remove_remote(&h, "mio").is_err());
}

/// M7: righe di contesto e spazi ignorati scelti nelle impostazioni. Lo staging parziale deve funzionare con
/// qualunque contesto ammesso (1–10): `git apply` riceve hunk con meno contesto del solito.
#[test]
fn diff_options_context_and_whitespace() {
    use harmonia_core::diff::DiffOptions;
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/doc.txt", &lines(20));
    fx.commit_all("r", "base");
    let changed = lines(20)
        .replace("riga 3\n", "riga TRE\n")
        .replace("riga 5\n", "riga CINQUE\n")
        .replace("riga 12\n", "    riga 12\n")
        .replace("riga 16\n", "riga 16\nriga nuova\n");
    fx.write("r/doc.txt", &changed);
    let (b, h) = fx.open("r");
    let doc = gp("doc.txt");
    let with = |context: u32, ignore_whitespace: bool| {
        b.working_patch_with(
            &h,
            &doc,
            false,
            false,
            &DiffOptions {
                context,
                ignore_whitespace,
                ignore_size_limit: false,
            },
        )
        .unwrap()
    };

    assert_eq!(with(10, false).hunks.len(), 1, "contesto 10: tutto in un blocco");
    let narrow = with(1, false);
    assert_eq!(narrow.hunks.len(), 3, "contesto 1: righe 3-5, riga 12, riga 16");
    assert!(
        with(1, true).hunks.iter().all(|h| h
            .lines
            .iter()
            .all(|l| !String::from_utf8_lossy(&l.content).contains("12"))),
        "spazi ignorati: la riga solo re-indentata non è una modifica"
    );
    assert_eq!(with(0, false).hunks.len(), 3, "contesto 0 portato a 1");

    // Stage della sola riga 5 (primo blocco) e della riga aggiunta (ultimo blocco) con contesto 1.
    let last = narrow.hunks.len() - 1;
    let sel = vec![
        (
            0,
            HunkSelection::Lines(
                pick(&narrow, 0, "5")
                    .union(&pick(&narrow, 0, "CINQUE"))
                    .copied()
                    .collect(),
            ),
        ),
        (last, HunkSelection::Lines(pick(&narrow, last, "nuova"))),
    ];
    b.apply_patch(
        &h,
        narrow.select(&sel, Direction::Forward).unwrap(),
        PatchTarget::Stage,
    )
    .unwrap();
    assert_eq!(
        index_content(&fx, "r", "doc.txt"),
        lines(20)
            .replace("riga 5\n", "riga CINQUE\n")
            .replace("riga 16\n", "riga 16\nriga nuova\n")
    );
    assert_eq!(
        std::fs::read_to_string(fx.path("r/doc.txt")).unwrap(),
        changed,
        "il file non cambia"
    );
}

/// I colori di sintassi si calcolano sui due lati ricostruiti da un solo testo più la patch: devono coincidere con i
/// contenuti veri, anche con fine riga CRLF, spazi ignorati, file nuovi e cancellati.
#[test]
fn diff_sides_match_the_real_contents() {
    let fx = Fixture::new();
    fx.init("r");
    fx.git("r", &["config", "core.autocrlf", "false"]);
    fx.write("r/doc.txt", &lines(60));
    fx.commit_all("r", "base");
    let (b, h) = fx.open("r");
    let doc = gp("doc.txt");
    let upto = |text: &str, n: usize| -> String { text.lines().take(n).map(|l| format!("{l}\n")).collect() };
    let check = |staged: bool, old: &str, new: &str, what: &str| {
        let patch = b.working_patch(&h, &doc, staged, false).unwrap();
        assert!(!patch.hunks.is_empty(), "{what}");
        let text =
            (!patch.covers_whole_file()).then(|| b.working_text(&h, &doc, staged, 1 << 20).unwrap().unwrap());
        let (a, z) = patch.sides(text.as_deref()).unwrap_or_else(|| panic!("{what}"));
        assert_eq!(a, upto(old, a.lines().count()), "vecchio: {what}");
        assert_eq!(z, upto(new, z.lines().count()), "nuovo: {what}");
        let last = patch.hunks.last().unwrap();
        assert!(z.lines().count() >= (last.new_start + last.new_len).saturating_sub(1) as usize);
    };

    let base = lines(60);
    let index = base
        .replace("riga 5\n", "")
        .replace("riga 30\n", "riga 30\nriga nuova\n");
    fx.write("r/doc.txt", &index);
    check(false, &base, &index, "due blocchi");
    fx.git("r", &["add", "."]);
    let disk = index.replace("riga 50\n", "riga CINQUANTA\n");
    fx.write("r/doc.txt", &disk);
    check(true, &base, &index, "in stage");
    check(false, &index, &disk, "non in stage");

    // Testo cambiato dopo il calcolo della patch: nessun lato inventato.
    let patch = b.working_patch(&h, &doc, false, false).unwrap();
    assert!(patch.sides(Some(&disk.replace("CINQUANTA", "altro"))).is_none());
    assert!(patch.sides(Some("corto\n")).is_none());
    assert!(patch.sides(None).is_none());
    assert!(
        b.working_text(&h, &doc, false, 10).unwrap().is_none(),
        "oltre il limite"
    );
    assert!(
        b.working_text(&h, &doc, true, 10).unwrap().is_none(),
        "oltre il limite, index"
    );

    fx.write("r/doc.txt", &disk.replace('\n', "\r\n"));
    check(false, &index, &disk, "CRLF");

    std::fs::remove_file(h.work_dir.as_ref().unwrap().join("doc.txt")).unwrap();
    check(false, &index, "", "cancellato");
}

/// `old name.txt` rinominato in `new name.txt` con due modifiche, tutto in stage.
fn staged_rename(fx: &Fixture) {
    fx.init("r");
    fx.write("r/old name.txt", &lines(20));
    fx.commit_all("r", "base");
    fx.git("r", &["mv", "old name.txt", "new name.txt"]);
    let changed = lines(20)
        .replace("riga 2\n", "riga DUE\n")
        .replace("riga 18\n", "riga DICIOTTO\n");
    fx.write("r/new name.txt", &changed);
    fx.git("r", &["add", "-A"]);
}

#[test]
fn staged_renames_can_be_unstaged_in_part_or_whole() {
    let fx = Fixture::new();
    staged_rename(&fx);
    let (b, h) = fx.open("r");
    let (old, new) = (gp("old name.txt"), gp("new name.txt"));
    let patch = b.renamed_patch(&h, &old, &new, &Default::default()).unwrap();
    assert_eq!(
        patch.hunks.len(),
        2,
        "solo le modifiche, non un file nuovo intero"
    );

    let first = patch
        .select(&[(0, HunkSelection::All)], Direction::Reverse)
        .unwrap();
    b.apply_patch(&h, first, PatchTarget::Unstage).unwrap();
    assert_eq!(
        index_content(&fx, "r", "new name.txt"),
        lines(20).replace("riga 18\n", "riga DICIOTTO\n")
    );
    let names = fx.git("r", &["diff", "--cached", "--name-status", "-M"]);
    assert!(names.starts_with('R'), "la rinomina resta: {names}");

    b.unstage(&h, &[old, new]).unwrap();
    assert_eq!(fx.git("r", &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn a_staged_rename_can_be_stashed_alone() {
    let fx = Fixture::new();
    staged_rename(&fx);
    fx.write("r/altro.txt", "resta\n");
    let (b, h) = fx.open("r");
    let paths = [gp("new name.txt"), gp("old name.txt")];
    b.stash_push(&h, None, &paths, true).unwrap();
    assert_eq!(fx.git("r", &["status", "--porcelain"]).trim(), "?? altro.txt");
    b.stash_apply(&h, 0, true).unwrap();
    assert!(!fx.path("r/old name.txt").exists());
    let text = std::fs::read_to_string(fx.path("r/new name.txt")).unwrap();
    assert!(text.contains("DICIOTTO"));
}

/// Un tag con lo stesso nome di un branch porta al tag, e troppi file per una riga di comando si passano comunque.
#[test]
fn tags_are_checked_out_detached_and_path_lists_have_no_size_limit() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    let tagged = fx.commit_all("r", "uno");
    fx.git("r", &["tag", "v1"]);
    fx.write("r/a.txt", "b\n");
    fx.commit_all("r", "due");
    fx.git("r", &["branch", "v1"]);
    let (b, h) = fx.open("r");
    b.checkout_tag(&h, "v1").unwrap();
    assert_eq!(fx.rev("r", "HEAD"), tagged);
    assert!(
        !fx.git_raw("r", &["symbolic-ref", "-q", "HEAD"]).status.success(),
        "HEAD staccato"
    );

    let paths: Vec<GitPath> = (0..1500)
        .map(|i| format!("una-cartella-dal-nome-lungo/file-numero-{i:05}.txt"))
        .map(|p| {
            fx.write(&format!("r/{p}"), "x\n");
            gp(&p)
        })
        .collect();
    b.stage(&h, &paths).unwrap();
    let staged = || fx.git("r", &["diff", "--cached", "--name-only"]).lines().count();
    assert_eq!(staged(), 1500);
    b.unstage(&h, &paths).unwrap();
    assert_eq!(staged(), 0);
    b.remove_untracked(&h, &paths).unwrap();
    assert!(
        !fx.path("r/una-cartella-dal-nome-lungo/file-numero-00000.txt")
            .exists()
    );
}
