//! Indice di ricerca, ricerca nel corpo e timeline su repository reali.

#![allow(clippy::unwrap_used)]

mod fixture;

use std::process::Command;
use std::sync::Arc;

use fixture::Fixture;
use harmonia_core::repo::{Cancel, CommitSummary};
use harmonia_git::{GitBackend, GixBackend};
use harmonia_workspace::search::{self, Query, RepoIndex};
use harmonia_workspace::{Outcome, RepoEntry};

/// Commit con data di autore e committer fissata (secondi Unix).
fn commit_at(fx: &Fixture, repo: &str, file: &str, message: &str, author: &str, time: i64) {
    fx.write(&format!("{repo}/{file}"), &format!("{message}\n"));
    fx.git(repo, &["add", "-A"]);
    let date = format!("@{time} +0000");
    let out = Command::new("git")
        .args(["commit", "-q", "-m", message])
        .current_dir(fx.path(repo))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", author)
        .env("GIT_AUTHOR_EMAIL", "a@example.com")
        .env("GIT_COMMITTER_NAME", author)
        .env("GIT_COMMITTER_EMAIL", "a@example.com")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

fn setup() -> Fixture {
    let fx = Fixture::new();
    for r in ["orders", "payments"] {
        fx.init(r);
    }
    commit_at(
        &fx,
        "orders",
        "a.txt",
        "JIRA-123: aggiunge ordini",
        "Ada Lovelace",
        1_000,
    );
    commit_at(
        &fx,
        "orders",
        "b.txt",
        "Corregge l'unità di misura",
        "Grace Hopper",
        2_000,
    );
    commit_at(
        &fx,
        "payments",
        "c.txt",
        "jira-123: pagamenti\n\nNel corpo: CHIAVE-SEGRETA-NEL-CORPO",
        "Ada Lovelace",
        3_000,
    );
    commit_at(&fx, "payments", "d.txt", "Refactor", "Linus", 4_000);
    // Lo stesso commit raggiungibile da due branch va indicizzato una volta sola.
    fx.git("payments", &["branch", "copia"]);
    fx.init("vuoto");
    fx
}

fn index(fx: &Fixture, backend: &GixBackend, repo: &str) -> Arc<RepoIndex> {
    Arc::new(RepoIndex::build(backend, &RepoEntry::new(fx.path(repo)), &Cancel::default()).unwrap())
}

fn summaries(hits: &[search::Hit]) -> Vec<&str> {
    hits.iter().map(|h| h.commit.summary.as_str()).collect()
}

#[test]
fn index_and_search() {
    let fx = setup();
    let b = GixBackend::without_index_refresh();
    let indices = [
        index(&fx, &b, "orders"),
        index(&fx, &b, "payments"),
        index(&fx, &b, "vuoto"),
    ];
    assert_eq!(
        (indices[0].len(), indices[1].len(), indices[2].len()),
        (2, 2, 0),
        "nessun doppione tra branch"
    );

    // Senza distinzione di maiuscole, dal più recente, su più repo.
    let hits = search::search(&indices, &Query::new("jira-123").unwrap(), 100);
    assert_eq!(
        summaries(&hits),
        ["jira-123: pagamenti", "JIRA-123: aggiunge ordini"]
    );
    assert_eq!(hits[0].repo.name(), "payments");

    // Autore, testo non ASCII, prefisso di SHA, limite, nessun risultato.
    let by_author = search::search(&indices, &Query::new("ada LOVE").unwrap(), 100);
    assert_eq!(by_author.len(), 2);
    assert_eq!(
        summaries(&search::search(&indices, &Query::new("UNITÀ").unwrap(), 100)),
        ["Corregge l'unità di misura"]
    );
    let target = fx.rev("payments", "HEAD");
    let prefix = target.short(7);
    let by_sha = search::search(&indices, &Query::new(&prefix.to_uppercase()).unwrap(), 100);
    assert!(
        by_sha.iter().any(|h| h.commit.id == target),
        "prefisso di SHA {prefix}"
    );
    assert_eq!(
        search::search(&indices, &Query::new("a").unwrap(), 1).len(),
        1,
        "limite"
    );
    assert!(search::search(&indices, &Query::new("niente-del-genere").unwrap(), 100).is_empty());
    assert!(Query::new("   ").is_none());

    // Il corpo non è nell'indice: lo trova solo la ricerca con git.
    assert!(search::search(&indices, &Query::new("CHIAVE-SEGRETA").unwrap(), 100).is_empty());
    let grep = search::grep_op(
        Arc::new(GixBackend::without_index_refresh()),
        vec!["chiave-segreta".into()],
        Vec::new(),
        50,
    );
    let found = grep(
        &RepoEntry::new(fx.path("payments")),
        &Cancel::default(),
        &mut |_| {},
    );
    assert!(
        matches!(&found, Outcome::Ok(c) if c.len() == 1 && c[0].summary == "jira-123: pagamenti"),
        "{found:?}"
    );
}

#[test]
fn timeline_since() {
    let fx = setup();
    let backend: Arc<dyn GitBackend> = Arc::new(GixBackend::without_index_refresh());
    let op = search::timeline_op(Arc::clone(&backend), 2_000, 3_500, 100);
    let times = |repo: &str| -> Vec<i64> {
        match op(&RepoEntry::new(fx.path(repo)), &Cancel::default(), &mut |_| {}) {
            Outcome::Ok(c) => c.iter().map(|x: &CommitSummary| x.time).collect(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(times("orders"), [2_000], "solo i commit dalla data di inizio");
    assert_eq!(times("payments"), [3_000], "solo fino alla data di fine");
    assert!(times("vuoto").is_empty());
    assert!(matches!(
        op(&RepoEntry::new(fx.path("manca")), &Cancel::default(), &mut |_| {}),
        Outcome::Skipped(_)
    ));
}
