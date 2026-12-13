//! `GixBackend` contro repository reali creati con la CLI `git`: lo stato letto deve coincidere con quello di git.

#![allow(clippy::unwrap_used)] // anche negli helper dei test, non solo nelle funzioni #[test].

mod fixture;

use std::collections::BTreeMap;

use fixture::Fixture;
use harmonia_core::diff::{DiffContent, DiffRow, LineKind};
use harmonia_core::history::CommitOrder;
use harmonia_core::repo::{Cancel, Change, Divergence, Head, InProgress};
use harmonia_git::{GitBackend, GitError, LogEvent, LogQuery, Net};

/// Stato dei file come mappa `path → (staged, unstaged, conflitto)` con le lettere di `git status --short`.
fn status_map(
    backend: &impl GitBackend,
    handle: &harmonia_core::repo::RepoHandle,
) -> BTreeMap<String, String> {
    let status = backend.status(handle).unwrap();
    status
        .files
        .iter()
        .map(|f| {
            let l = |c: &Option<Change>| c.as_ref().map_or(' ', Change::letter);
            let flags = if f.conflicted {
                "UU".to_owned()
            } else {
                format!("{}{}", l(&f.staged), l(&f.unstaged))
            };
            (f.path.display().trim_end_matches('/').to_owned(), flags)
        })
        .collect()
}

#[test]
fn status_matches_git_short_status() {
    let fx = Fixture::new();
    fx.init("r");
    for f in ["b.txt", "c.txt", "rename-me.txt"] {
        fx.write(&format!("r/{f}"), &format!("{f}\nriga 2\nriga 3\n"));
    }
    fx.commit_all("r", "base");

    fx.write("r/new.txt", "nuovo\n");
    fx.git("r", &["add", "new.txt"]);
    fx.write("r/b.txt", "b.txt\nstaged\nriga 3\n");
    fx.git("r", &["add", "b.txt"]);
    fx.write("r/b.txt", "b.txt\nstaged\nanche non staged\n");
    std::fs::remove_file(fx.path("r/c.txt")).unwrap();
    fx.git("r", &["mv", "rename-me.txt", "renamed.txt"]);
    fx.write("r/loose.txt", "u\n");
    fx.write("r/untracked-dir/inner.txt", "u\n");

    let (backend, handle) = fx.open("r");
    let ours = status_map(&backend, &handle);
    let expected: BTreeMap<String, String> = [
        ("b.txt", "MM"),
        ("c.txt", " D"),
        ("loose.txt", " ?"),
        ("new.txt", "A "),
        ("renamed.txt", "R "),
        ("untracked-dir", " ?"),
    ]
    .into_iter()
    .map(|(p, s)| (p.to_owned(), s.to_owned()))
    .collect();
    assert_eq!(ours, expected);

    // Il rename conosce l'origine.
    let status = backend.status(&handle).unwrap();
    let renamed = status
        .files
        .iter()
        .find(|f| f.path.display() == "renamed.txt")
        .unwrap();
    assert!(matches!(&renamed.staged, Some(Change::Renamed { from }) if from.display() == "rename-me.txt"));
    assert!(status.is_dirty());
    assert_eq!(
        status.head,
        Head::Branch {
            name: "main".into(),
            target: fx.rev("r", "HEAD")
        }
    );
    // La variante senza thread interni (dashboard) dà lo stesso risultato.
    assert_eq!(backend.status_sequential(&handle).unwrap(), status);
}

#[test]
fn merge_conflict_is_reported() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/f.txt", "base\n");
    fx.commit_all("r", "base");
    fx.git("r", &["checkout", "-q", "-b", "other"]);
    fx.write("r/f.txt", "other\n");
    fx.commit_all("r", "other");
    fx.git("r", &["checkout", "-q", "main"]);
    fx.write("r/f.txt", "main\n");
    fx.commit_all("r", "main");
    assert!(
        !fx.git_raw("r", &["merge", "other"]).status.success(),
        "il merge deve andare in conflitto"
    );

    let (backend, handle) = fx.open("r");
    let status = backend.status(&handle).unwrap();
    assert_eq!(status.in_progress, Some(InProgress::Merge));
    assert_eq!(status.conflicts(), 1);
    assert_eq!(
        status_map(&backend, &handle).get("f.txt").map(String::as_str),
        Some("UU")
    );
}

#[test]
fn head_states() {
    let fx = Fixture::new();
    fx.init("r");
    let (backend, handle) = fx.open("r");
    assert_eq!(
        backend.head(&handle).unwrap(),
        Head::Unborn { name: "main".into() }
    );

    fx.write("r/a.txt", "1\n");
    let first = fx.commit_all("r", "uno");
    fx.write("r/a.txt", "2\n");
    fx.commit_all("r", "due");
    fx.git("r", &["checkout", "-q", "--detach", "HEAD~1"]);
    assert_eq!(backend.head(&handle).unwrap(), Head::Detached(first));

    // Path in una sottocartella: si risale al repository; una cartella qualunque non è un repo.
    fx.write("r/sub/dir/x.txt", "x\n");
    assert_eq!(
        backend.open(&fx.path("r/sub/dir")).unwrap().git_dir,
        handle.git_dir
    );
    let outside = fx.path("not-a-repo");
    std::fs::create_dir_all(&outside).unwrap();
    assert!(matches!(backend.open(&outside), Err(GitError::NotARepository(_))));
}

/// In un worktree collegato ref, configurazione e `info/exclude` stanno nella `.git` del repository principale.
#[test]
fn linked_worktree_knows_the_common_dir() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "1\n");
    fx.commit_all("r", "uno");
    let wt = fx.path("wt");
    fx.git(
        "r",
        &["worktree", "add", "-q", "-b", "altro", wt.to_str().unwrap()],
    );

    let (backend, main) = fx.open("r");
    assert_eq!(main.common_dir, main.git_dir);
    let linked = backend.open(&wt).unwrap();
    assert_ne!(linked.git_dir, linked.common_dir);
    let canonical = |p: &std::path::Path| std::fs::canonicalize(p).unwrap();
    assert_eq!(canonical(&linked.common_dir), canonical(&main.git_dir));
    assert!(
        !linked
            .common_dir
            .components()
            .any(|c| c == std::path::Component::ParentDir),
        "{}",
        linked.common_dir.display()
    );
}

#[test]
fn refs_upstream_tags_and_stashes() {
    let fx = Fixture::new();
    fx.git("", &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    fx.clone("remote.git", "work");
    fx.write("work/a.txt", "a\n");
    fx.commit_all("work", "init");
    fx.git("work", &["push", "-q", "origin", "main"]);
    fx.git("work", &["tag", "-a", "v1.0", "-m", "release"]);
    fx.git("work", &["tag", "light"]);

    // Un altro clone pubblica un commit: `work` sarà indietro di 1.
    fx.clone("remote.git", "other");
    fx.write("other/x.txt", "x\n");
    fx.commit_all("other", "remoto");
    fx.git("other", &["push", "-q", "origin", "main"]);
    // `work` va avanti di 2.
    for i in 0..2 {
        fx.write("work/a.txt", &format!("a{i}\n"));
        fx.commit_all("work", &format!("locale {i}"));
    }
    fx.git("work", &["fetch", "-q"]);
    fx.git("work", &["branch", "feature"]);
    fx.write("work/a.txt", "stash 1\n");
    fx.git("work", &["stash", "push", "-q", "-m", "primo"]);
    fx.write("work/a.txt", "stash 2\n");
    fx.git("work", &["stash", "push", "-q", "-m", "secondo"]);

    let (backend, handle) = fx.open("work");
    let refs = backend.refs(&handle).unwrap();

    let names: Vec<_> = refs.local.iter().map(|b| (b.name.as_str(), b.is_head)).collect();
    assert_eq!(names, [("feature", false), ("main", true)]);
    let main = refs.local.iter().find(|b| b.name == "main").unwrap();
    let upstream = main.upstream.as_ref().unwrap();
    assert_eq!(upstream.name, "origin/main");
    assert_eq!(upstream.divergence, Some(Divergence { ahead: 2, behind: 1 }));
    assert!(
        refs.local
            .iter()
            .find(|b| b.name == "feature")
            .unwrap()
            .upstream
            .is_none()
    );

    // `origin/HEAD` non è un branch.
    let remote: Vec<_> = refs.remote.iter().map(|b| b.full_name()).collect();
    assert_eq!(remote, ["origin/main"]);
    assert_eq!(refs.remotes.len(), 1);
    assert!(
        refs.remotes[0]
            .fetch_url
            .as_deref()
            .is_some_and(|u| u.contains("remote.git"))
    );

    let tags: Vec<_> = refs.tags.iter().map(|t| (t.name.as_str(), t.annotated)).collect();
    assert_eq!(tags, [("light", false), ("v1.0", true)]);
    let first_commit = fx.rev("work", "v1.0^{commit}");
    assert!(
        refs.tags.iter().all(|t| t.target == first_commit),
        "i tag annotati puntano al commit, non all'oggetto tag"
    );

    let stashes: Vec<_> = refs
        .stashes
        .iter()
        .map(|s| (s.index, s.message.ends_with("secondo")))
        .collect();
    assert_eq!(stashes, [(0, true), (1, false)], "stash@{{0}} è il più recente");

    // Lo status vede la stessa divergenza.
    let status = backend.status(&handle).unwrap();
    assert_eq!(
        status.upstream.and_then(|u| u.divergence),
        Some(Divergence { ahead: 2, behind: 1 })
    );
}

#[test]
fn ignored_follows_gitignore_including_nested_paths() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/.gitignore", "build/\n*.log\n!keep.log\n");
    fx.write("r/build/out/obj.o", "x");
    fx.write("r/src/main.rs", "fn main() {}\n");
    let (backend, handle) = fx.open("r");
    let paths = [
        "build",
        "build/out/obj.o",
        "app.log",
        "keep.log",
        "src/main.rs",
        "nuovo.txt",
    ];
    let ignored = backend.ignored(&handle, &paths.map(Into::into)).unwrap();
    assert_eq!(ignored, [true, true, true, false, false, false]);
}

#[test]
fn commit_detail_and_file_diff() {
    let fx = Fixture::new();
    fx.init("r");
    let lines: String = (1..=20).map(|i| format!("riga {i}\n")).collect();
    fx.write("r/doc.txt", &lines);
    fx.write(
        "r/old-name.txt",
        "contenuto che si sposta\nseconda riga\nterza riga\n",
    );
    fx.write("r/gone.txt", "addio\n");
    let root = fx.commit_all("r", "radice");

    fx.write(
        "r/doc.txt",
        &lines.replace("riga 2\n", "riga DUE\n").replace("riga 18\n", ""),
    );
    fx.git("r", &["mv", "old-name.txt", "new-name.txt"]);
    std::fs::remove_file(fx.path("r/gone.txt")).unwrap();
    fx.write("r/bin.dat", "\0\x01\x02binario");
    let head = fx.commit_all("r", "modifiche\n\ncorpo del messaggio");

    let (backend, handle) = fx.open("r");
    let root_detail = backend.commit(&handle, &root).unwrap();
    assert!(root_detail.parents.is_empty());
    assert!(
        root_detail
            .files
            .iter()
            .all(|f| f.change == Change::Added && f.old.is_none())
    );

    let detail = backend.commit(&handle, &head).unwrap();
    assert_eq!(detail.parents, [root]);
    assert_eq!(detail.message, "modifiche\n\ncorpo del messaggio\n");
    assert_eq!(
        (detail.author.name.as_str(), detail.author.email.as_str()),
        ("Ada", "ada@example.com")
    );
    assert_eq!(detail.author.offset_seconds, 3600);
    let files: Vec<_> = detail
        .files
        .iter()
        .map(|f| (f.path.display().into_owned(), f.change.letter()))
        .collect();
    assert_eq!(
        files,
        [
            ("bin.dat".into(), 'A'),
            ("doc.txt".into(), 'M'),
            ("gone.txt".into(), 'D'),
            ("new-name.txt".into(), 'R')
        ]
    );

    // Diff testuale: stesso contenuto e stesse intestazioni di `git show`.
    let doc = detail
        .files
        .iter()
        .find(|f| f.path.display() == "doc.txt")
        .unwrap();
    let diff = backend.file_diff(&handle, doc).unwrap();
    let DiffContent::Text {
        rows,
        additions,
        deletions,
        truncated,
    } = &diff.content
    else {
        panic!("atteso un diff testuale: {:?}", diff.content)
    };
    assert_eq!((*additions, *deletions, *truncated), (1, 2, false));
    let ours: Vec<String> = rows
        .iter()
        .map(|r| match r {
            DiffRow::Hunk(h) => h.clone(),
            DiffRow::Line(l) => {
                let p = match l.kind {
                    LineKind::Context => ' ',
                    LineKind::Added => '+',
                    LineKind::Removed => '-',
                };
                format!("{p}{}", l.text)
            }
        })
        .collect();
    let git = fx.git(
        "r",
        &[
            "show",
            "--format=",
            "--no-color",
            "--diff-algorithm=histogram",
            "HEAD",
            "--",
            "doc.txt",
        ],
    );
    let git: Vec<String> = git
        .lines()
        .skip_while(|l| !l.starts_with("@@"))
        .map(|l| {
            if l.starts_with("@@") {
                l.split(" @@").next().unwrap().to_owned() + " @@"
            } else {
                l.to_owned()
            }
        })
        .collect();
    assert_eq!(ours, git);
    assert!(
        diff.old_text.is_some() && diff.new_text.is_some(),
        "testi completi per l'highlighting"
    );

    let bin = detail
        .files
        .iter()
        .find(|f| f.path.display() == "bin.dat")
        .unwrap();
    assert!(matches!(
        backend.file_diff(&handle, bin).unwrap().content,
        DiffContent::Binary { .. }
    ));
    let gone = detail
        .files
        .iter()
        .find(|f| f.path.display() == "gone.txt")
        .unwrap();
    let gone_diff = backend.file_diff(&handle, gone).unwrap();
    assert!(
        matches!(&gone_diff.content, DiffContent::Text { rows, .. } if rows[0] == DiffRow::Hunk("@@ -1 +0,0 @@".into()))
    );
}

#[test]
fn log_streams_children_before_parents_and_can_be_cancelled() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "0\n");
    fx.commit_all("r", "base");
    fx.git("r", &["checkout", "-q", "-b", "feature"]);
    for i in 0..3 {
        fx.write("r/f.txt", &format!("{i}\n"));
        fx.commit_all("r", &format!("feature {i}"));
    }
    fx.git("r", &["checkout", "-q", "main"]);
    for i in 0..3 {
        fx.write("r/a.txt", &format!("main {i}\n"));
        fx.commit_all("r", &format!("main {i}"));
    }
    fx.git("r", &["merge", "-q", "--no-ff", "-m", "merge", "feature"]);
    let (backend, handle) = fx.open("r");

    for order in [
        CommitOrder::Auto,
        CommitOrder::Topo,
        CommitOrder::GitDate,
        CommitOrder::Date,
    ] {
        let mut commits = Vec::new();
        let mut started = None;
        let query = LogQuery {
            order,
            first_batch: 2,
            batch: 3,
            revs: None,
        };
        let outcome = backend
            .log(&handle, &query, &Cancel::default(), &mut |e| match e {
                LogEvent::Started { order } => started = Some(order),
                LogEvent::Batch(b) => commits.extend(b),
            })
            .unwrap();
        assert!(!outcome.cancelled);
        assert_eq!(commits.len(), 8, "{order:?}");
        if order == CommitOrder::Auto {
            assert_eq!(started, Some(CommitOrder::Topo), "repo piccolo → topo-order");
        }
        if order != CommitOrder::Date {
            // Ordini topologici: ogni genitore dopo tutti i suoi figli.
            let pos: BTreeMap<_, _> = commits.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
            for (i, c) in commits.iter().enumerate() {
                assert!(
                    c.parents.iter().all(|p| pos[&p.id] > i),
                    "{order:?}: genitore prima del figlio"
                );
            }
        }
    }

    let cancel = Cancel::default();
    cancel.cancel();
    let outcome = backend
        .log(&handle, &LogQuery::default(), &cancel, &mut |_| {})
        .unwrap();
    assert!(outcome.cancelled);
}

#[test]
fn fetch_reports_remote_ref_changes_and_errors() {
    use std::time::Duration;
    let fx = Fixture::new();
    fx.git("", &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    fx.clone("remote.git", "work");
    fx.write("work/a.txt", "a\n");
    fx.commit_all("work", "init");
    fx.git("work", &["push", "-q", "origin", "main"]);
    fx.clone("remote.git", "other");
    fx.write("other/a.txt", "b\n");
    fx.commit_all("other", "remoto");
    fx.git("other", &["push", "-q", "origin", "main"]);
    fx.git("other", &["push", "-q", "origin", "main:refs/heads/nuovo"]);

    let (backend, handle) = fx.open("work");
    let mut progress_lines = 0;
    let timeout = Duration::from_secs(60);
    let summary = backend
        .fetch(
            &handle,
            &mut Net::new(timeout, &Cancel::default(), &mut |_| progress_lines += 1),
        )
        .unwrap();
    assert_eq!((summary.new, summary.updated, summary.deleted), (1, 1, 0));
    assert!(progress_lines > 0, "il progresso di git viene inoltrato");
    assert!(backend.last_fetch(&handle).is_some());
    let again = backend
        .fetch(&handle, &mut Net::new(timeout, &Cancel::default(), &mut |_| {}))
        .unwrap();
    assert!(again.is_empty(), "secondo fetch: nessuna novità");

    let cancelled = Cancel::default();
    cancelled.cancel();
    assert!(matches!(
        backend.fetch(&handle, &mut Net::new(timeout, &cancelled, &mut |_| {})),
        Err(GitError::Cancelled)
    ));

    fx.init("solo");
    let (_, solo) = fx.open("solo");
    assert!(matches!(
        backend.fetch(&solo, &mut Net::new(timeout, &Cancel::default(), &mut |_| {})),
        Err(GitError::NoRemote)
    ));

    let missing = fx.path("non-esiste.git");
    fx.git("solo", &["remote", "add", "origin", &missing.to_string_lossy()]);
    match backend.fetch(&solo, &mut Net::new(timeout, &Cancel::default(), &mut |_| {})) {
        Err(GitError::Command(message)) => {
            assert!(!message.is_empty() && !message.contains('%'), "{message}")
        }
        other => panic!("atteso errore del comando, ottenuto {other:?}"),
    }
}

#[test]
fn commit_summary_and_last_fetch() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    let id = fx.commit_all("r", "oggetto del commit\n\ncorpo");
    let (backend, handle) = fx.open("r");
    let s = backend.commit_summary(&handle, &id).unwrap();
    assert_eq!(
        (s.summary.as_str(), s.author.as_str()),
        ("oggetto del commit", "Ada")
    );
    assert_eq!(s.time, 1_767_319_445, "2026-01-02T03:04:05+0100");
    assert!(backend.last_fetch(&handle).is_none(), "mai fatto fetch");
}

/// I commit raggiungibili solo da un tag (ramo cancellato) arrivano con una seconda visita: una volta sola,
/// in ogni ordine, come `git rev-list --all`.
#[test]
fn log_includes_tag_only_commits_once() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/a.txt", "a\n");
    fx.commit_all("r", "base");
    fx.git("r", &["checkout", "-q", "-b", "release"]);
    fx.write("r/b.txt", "b\n");
    fx.commit_all("r", "solo release 1");
    fx.write("r/b.txt", "c\n");
    fx.commit_all("r", "solo release 2");
    fx.git("r", &["tag", "v1"]);
    fx.git("r", &["checkout", "-q", "main"]);
    fx.git("r", &["branch", "-D", "release"]);
    fx.write("r/a.txt", "d\n");
    fx.commit_all("r", "main dopo");
    fx.git("r", &["tag", "v0", "HEAD~1"]); // tag su un commit già raggiungibile da main
    let expected: usize = fx
        .git("r", &["rev-list", "--all", "--count"])
        .trim()
        .parse()
        .unwrap();
    assert_eq!(expected, 4);
    let (backend, handle) = fx.open("r");
    for order in [CommitOrder::Topo, CommitOrder::Date, CommitOrder::GitDate] {
        let mut commits = Vec::new();
        let query = LogQuery {
            order,
            first_batch: 1,
            batch: 1,
            revs: None,
        };
        backend
            .log(&handle, &query, &Cancel::default(), &mut |e| {
                if let LogEvent::Batch(b) = e {
                    commits.extend(b);
                }
            })
            .unwrap();
        let mut ids: Vec<_> = commits.iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!((commits.len(), ids.len()), (expected, expected), "{order:?}");
        assert!(commits.iter().any(|c| c.summary == "solo release 2"), "{order:?}");
    }
}

/// Indice con dati di stat superati (qui: file riscritto con lo stesso contenuto, come dopo un clone o un checkout):
/// lo status di `GixBackend::new()` lo fa aggiornare in background con `git update-index --refresh`.
#[test]
fn outdated_index_is_refreshed_in_background() {
    let fx = Fixture::new();
    fx.init("r");
    for i in 0..20 {
        fx.write(&format!("r/f{i}.txt"), &format!("contenuto {i}\n"));
    }
    fx.commit_all("r", "base");
    std::thread::sleep(std::time::Duration::from_millis(50));
    for i in 0..20 {
        fx.write(&format!("r/f{i}.txt"), &format!("contenuto {i}\n"));
    }
    let index = fx.path("r/.git/index");
    let before = std::fs::metadata(&index).unwrap().modified().unwrap();
    let (_, handle) = fx.open("r");
    let backend = harmonia_git::GixBackend::new();
    let status = backend.status(&handle).unwrap();
    assert!(status.files.is_empty(), "stesso contenuto: nessuna modifica");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::metadata(&index).unwrap().modified().unwrap() == before {
        assert!(
            std::time::Instant::now() < deadline,
            "l'indice non è stato aggiornato"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(backend.status(&handle).unwrap().files.is_empty());
}

/// Filtri della history: visita da revisioni scelte (filtro per branch) e commit che toccano un percorso.
#[test]
fn log_from_chosen_revisions_and_commits_touching_a_path() {
    let fx = Fixture::new();
    fx.init("r");
    fx.write("r/src/a.txt", "1");
    let c1 = fx.commit_all("r", "uno");
    fx.write("r/docs dir/b.txt", "1");
    let c2 = fx.commit_all("r", "due");
    fx.git("r", &["switch", "-q", "-c", "side"]);
    fx.write("r/src/a.txt", "2");
    let c3 = fx.commit_all("r", "tre");
    fx.git("r", &["switch", "-q", "main"]);
    let (b, h) = fx.open("r");
    let cancel = Cancel::default();

    let log = |revs: Option<Vec<String>>| {
        let mut ids = Vec::new();
        let query = LogQuery {
            revs,
            ..LogQuery::default()
        };
        b.log(&h, &query, &cancel, &mut |e| {
            if let LogEvent::Batch(batch) = e {
                ids.extend(batch.into_iter().map(|c| c.id));
            }
        })
        .map(|_| ids)
    };
    assert_eq!(log(None).unwrap().len(), 3);
    assert_eq!(log(Some(vec!["HEAD".into()])).unwrap(), [c2, c1]);
    assert_eq!(log(Some(vec!["side".into()])).unwrap(), [c3, c2, c1]);
    assert!(log(Some(vec!["manca".into()])).is_err());

    let mut src = b.commits_touching(&h, "src", &cancel).unwrap();
    src.sort();
    let mut expected = vec![c1, c3];
    expected.sort();
    assert_eq!(src, expected, "cartella, in tutti i branch");
    assert_eq!(b.commits_touching(&h, "docs dir/b.txt/", &cancel).unwrap(), [c2]);
    assert!(
        b.commits_touching(&h, "*.txt", &cancel).unwrap().is_empty(),
        "nessun glob"
    );
    assert!(b.commits_touching(&h, "manca", &cancel).unwrap().is_empty());
}

/// Stato dei submodule letto con gix, e aggiornamento. Il download iniziale lo fa la fixture: con URL locali git
/// lo permette solo con `protocol.file.allow`, che il backend (giustamente) non imposta; dopo un `deinit` il
/// repository del submodule resta in `.git/modules` e l'aggiornamento non scarica niente.
#[test]
fn submodules_state_and_update() {
    use harmonia_core::repo::SubmoduleState::{Changed, NotInitialized, UpToDate};
    let fx = Fixture::new();
    for r in ["lib", "other", "app"] {
        fx.init(r);
        fx.write(&format!("{r}/f.txt"), r);
        fx.commit_all(r, "init");
    }
    let allow = ["-c", "protocol.file.allow=always"];
    for (src, path) in [("lib", "libs/lib"), ("other", "my other")] {
        let url = fx
            .path(src)
            .display()
            .to_string()
            .replace(std::path::MAIN_SEPARATOR, "/");
        fx.git(
            "app",
            &[&allow[..], &["submodule", "add", "-q", &url, path]].concat(),
        );
    }
    fx.commit_all("app", "submodule");
    fx.clone("app", "clone");
    let (b, h) = fx.open("clone");
    let state = |b: &dyn GitBackend| -> Vec<(String, harmonia_core::repo::SubmoduleState)> {
        b.submodules(&h)
            .unwrap()
            .iter()
            .map(|s| (s.path.display().into_owned(), s.state()))
            .collect()
    };
    assert_eq!(
        state(&b),
        [
            ("libs/lib".into(), NotInitialized),
            ("my other".into(), NotInitialized)
        ]
    );
    let subs = b.submodules(&h).unwrap();
    assert!(subs[0].url.as_deref().is_some_and(|u| u.ends_with("/lib")));
    assert!(
        subs.iter()
            .all(|s| s.recorded.is_some() && s.checked_out.is_none())
    );

    fx.git(
        "clone",
        &[&allow[..], &["submodule", "update", "-q", "--init"]].concat(),
    );
    assert_eq!(
        state(&b),
        [("libs/lib".into(), UpToDate), ("my other".into(), UpToDate)]
    );

    fx.write("lib/g.txt", "x");
    fx.commit_all("lib", "nuovo");
    fx.git("clone/libs/lib", &["pull", "-q", "origin", "main"]);
    fx.git("clone", &["submodule", "deinit", "-q", "-f", "my other"]);
    assert_eq!(
        state(&b),
        [("libs/lib".into(), Changed), ("my other".into(), NotInitialized)]
    );

    b.submodule_update(&h, &[subs[1].path.clone()]).unwrap();
    assert_eq!(
        state(&b),
        [("libs/lib".into(), Changed), ("my other".into(), UpToDate)],
        "solo quello indicato"
    );
    b.submodule_update(&h, &[]).unwrap();
    assert_eq!(
        state(&b),
        [("libs/lib".into(), UpToDate), ("my other".into(), UpToDate)]
    );

    let (b2, h2) = fx.open("lib");
    assert!(b2.submodules(&h2).unwrap().is_empty());
}
