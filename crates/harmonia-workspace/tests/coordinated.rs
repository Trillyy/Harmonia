//! Operazioni coordinate su repo reali: ogni operazione esegue dove deve e salta, con il motivo, dove non deve.

#![allow(clippy::unwrap_used)]

mod fixture;

use std::sync::Arc;
use std::time::{Duration, Instant};

use fixture::Fixture;
use harmonia_core::repo::{Cancel, PullMode};
use harmonia_git::{GitBackend, GixBackend};
use harmonia_workspace::bulk::RepoOp;
use harmonia_workspace::coordinated;
use harmonia_workspace::rules::MissingBranch;
use harmonia_workspace::{Outcome, RepoEntry};

fn backend() -> Arc<dyn GitBackend> {
    Arc::new(GixBackend::without_index_refresh())
}

fn run(op: &Arc<RepoOp<String>>, fx: &Fixture, repo: &str) -> Outcome<String> {
    op(&RepoEntry::new(fx.path(repo)), &Cancel::default(), &mut |_| {})
}

fn skipped(o: &Outcome<String>, why: &str) -> bool {
    matches!(o, Outcome::Skipped(s) if s.contains(why))
}

/// Repo `name` clonato da un remote bare con un commit su `main`.
fn cloned(fx: &Fixture, name: &str) {
    let remote = format!("{name}.git");
    fx.git("", &["init", "-q", "--bare", "-b", "main", &remote]);
    fx.clone(&remote, name);
    fx.write(&format!("{name}/a.txt"), "a\n");
    fx.commit_all(name, "init");
    fx.git(name, &["push", "-q", "origin", "main"]);
}

fn current_branch(fx: &Fixture, repo: &str) -> String {
    fx.git(repo, &["branch", "--show-current"]).trim().to_owned()
}

#[test]
fn coordinated_branches() {
    let fx = Fixture::new();
    for r in ["clean", "dirty", "has"] {
        cloned(&fx, r);
    }
    fx.write("dirty/a.txt", "modificato\n");
    fx.git("has", &["branch", "feature/x"]);
    let b = backend();

    let create = coordinated::create_branch_op(Arc::clone(&b), "feature/x".into(), None, true);
    assert!(matches!(run(&create, &fx, "clean"), Outcome::Ok(_)));
    assert!(
        matches!(run(&create, &fx, "dirty"), Outcome::Ok(_)),
        "creare e passare porta con sé le modifiche"
    );
    assert!(skipped(&run(&create, &fx, "has"), "esiste già"));
    assert_eq!(current_branch(&fx, "clean"), "feature/x");

    // Checkout di main: il repo con modifiche viene saltato e resta dov'è.
    let back = coordinated::checkout_op(Arc::clone(&b), "main".into(), MissingBranch::Skip, true);
    assert!(matches!(run(&back, &fx, "clean"), Outcome::Ok(t) if t == "checkout"));
    assert!(skipped(&run(&back, &fx, "dirty"), "modifiche locali"));
    assert_eq!(current_branch(&fx, "dirty"), "feature/x");
    assert!(skipped(&run(&back, &fx, "has"), "già attivo"));

    // Branch presente solo sul remote: git crea il locale che lo segue.
    fx.git("has", &["push", "-q", "origin", "feature/x"]);
    fx.git("has", &["branch", "-D", "feature/x"]);
    fx.git("has", &["fetch", "-q"]);
    let remote_only = coordinated::checkout_op(Arc::clone(&b), "feature/x".into(), MissingBranch::Skip, true);
    assert!(matches!(run(&remote_only, &fx, "has"), Outcome::Ok(t) if t.contains("remoto")));
    assert_eq!(
        fx.git("has", &["rev-parse", "--abbrev-ref", "feature/x@{upstream}"])
            .trim(),
        "origin/feature/x"
    );

    // Branch assente: saltato o creato secondo la regola.
    let skip = coordinated::checkout_op(Arc::clone(&b), "nessuno".into(), MissingBranch::Skip, true);
    assert!(skipped(&run(&skip, &fx, "clean"), "assente"));
    let create_missing = coordinated::checkout_op(
        Arc::clone(&b),
        "nessuno".into(),
        MissingBranch::CreateFromHead,
        true,
    );
    assert!(matches!(run(&create_missing, &fx, "clean"), Outcome::Ok(t) if t.contains("HEAD")));

    // Eliminazione: mai il branch corrente; i non uniti solo con force.
    let del = coordinated::delete_branch_op(Arc::clone(&b), "nessuno".into(), false);
    assert!(skipped(&run(&del, &fx, "clean"), "corrente"));
    fx.git("clean", &["switch", "-q", "main"]);
    fx.git("clean", &["switch", "-q", "-c", "lavoro"]);
    fx.write("clean/w.txt", "w\n");
    fx.commit_all("clean", "non unito");
    fx.git("clean", &["switch", "-q", "main"]);
    let del_soft = coordinated::delete_branch_op(Arc::clone(&b), "lavoro".into(), false);
    assert!(
        matches!(run(&del_soft, &fx, "clean"), Outcome::Failed(_)),
        "non unito senza force"
    );
    let del_force = coordinated::delete_branch_op(Arc::clone(&b), "lavoro".into(), true);
    assert!(matches!(run(&del_force, &fx, "clean"), Outcome::Ok(_)));
    assert!(skipped(&run(&del_force, &fx, "clean"), "assente"));
}

#[test]
fn coordinated_commit_tag_push_and_pull() {
    let fx = Fixture::new();
    for r in ["a", "b"] {
        cloned(&fx, r);
    }
    let be = backend();
    fx.write("a/new.txt", "x\n");
    fx.git("a", &["add", "new.txt"]);
    let commit = coordinated::commit_op(Arc::clone(&be), "JIRA-1: stesso messaggio".into(), false);
    assert!(matches!(run(&commit, &fx, "a"), Outcome::Ok(t) if t.contains('1')));
    assert!(skipped(&run(&commit, &fx, "b"), "niente in stage"));
    assert_eq!(
        fx.git("a", &["log", "-1", "--format=%s"]).trim(),
        "JIRA-1: stesso messaggio"
    );

    let tag = coordinated::tag_op(Arc::clone(&be), "v1.0".into(), Some("rilascio".into()), true);
    assert!(matches!(run(&tag, &fx, "b"), Outcome::Ok(t) if t.contains("origin")));
    assert!(
        !fx.git("b.git", &["tag", "--list", "v1.0"]).trim().is_empty(),
        "tag pubblicato"
    );
    assert_eq!(fx.git("b", &["cat-file", "-t", "v1.0"]).trim(), "tag", "annotato");
    assert!(skipped(&run(&tag, &fx, "b"), "già presente"));

    // Push: senza upstream saltato, oppure pubblicato con -u.
    fx.git("b", &["switch", "-q", "-c", "nuovo"]);
    fx.write("b/n.txt", "n\n");
    fx.commit_all("b", "nuovo");
    let no_up = coordinated::push_all_op(Arc::clone(&be), false, None);
    assert!(skipped(&run(&no_up, &fx, "b"), "upstream"));
    let up = coordinated::push_all_op(Arc::clone(&be), true, None);
    assert!(matches!(run(&up, &fx, "b"), Outcome::Ok(t) if t.contains("origin/nuovo")));
    assert!(
        matches!(run(&up, &fx, "a"), Outcome::Ok(_)),
        "main di a: commit coordinato pubblicato"
    );
    assert_eq!(
        fx.git("a.git", &["log", "-1", "--format=%s", "main"]).trim(),
        "JIRA-1: stesso messaggio"
    );

    // Pull: i repo con modifiche vengono saltati.
    fx.write("a/a.txt", "sporco\n");
    let pull = coordinated::pull_all_op(Arc::clone(&be), PullMode::FastForwardOnly, true, None);
    assert!(skipped(&run(&pull, &fx, "a"), "modifiche locali"));
    assert!(matches!(run(&pull, &fx, "b"), Outcome::Ok(_)));
}

#[test]
fn coordinated_tag_delete_local_and_remote() {
    let fx = Fixture::new();
    for r in ["a", "b"] {
        cloned(&fx, r);
    }
    let be = backend();
    let tag = coordinated::tag_op(Arc::clone(&be), "v2.0".into(), None, true);
    assert!(matches!(run(&tag, &fx, "a"), Outcome::Ok(_)));
    assert!(matches!(run(&tag, &fx, "b"), Outcome::Ok(_)));

    // Solo locale: sul remote resta.
    let local = coordinated::delete_tag_op(Arc::clone(&be), "v2.0".into(), false);
    assert!(matches!(run(&local, &fx, "a"), Outcome::Ok(_)));
    assert!(fx.git("a", &["tag", "--list", "v2.0"]).trim().is_empty());
    assert!(!fx.git("a.git", &["tag", "--list", "v2.0"]).trim().is_empty());
    assert!(skipped(&run(&local, &fx, "a"), "assente"));

    // Anche sul remote.
    let remote = coordinated::delete_tag_op(Arc::clone(&be), "v2.0".into(), true);
    assert!(matches!(run(&remote, &fx, "b"), Outcome::Ok(t) if t.contains("origin")));
    assert!(fx.git("b", &["tag", "--list", "v2.0"]).trim().is_empty());
    assert!(fx.git("b.git", &["tag", "--list", "v2.0"]).trim().is_empty());
}

#[test]
fn batch_clone() {
    let fx = Fixture::new();
    cloned(&fx, "src");
    let op = coordinated::clone_op(backend(), None);
    let mut entry = RepoEntry::new(fx.path("out/copia"));
    entry.url = Some(fx.path("src.git").to_string_lossy().into_owned());
    assert!(matches!(
        op(&entry, &Cancel::default(), &mut |_| {}),
        Outcome::Ok(_)
    ));
    assert!(fx.path("out/copia/a.txt").exists());
    assert!(skipped(
        &op(&entry, &Cancel::default(), &mut |_| {}),
        "già presente"
    ));

    let mut bad = RepoEntry::new(fx.path("out/rotto"));
    bad.url = Some(fx.path("non-esiste.git").to_string_lossy().into_owned());
    assert!(matches!(
        op(&bad, &Cancel::default(), &mut |_| {}),
        Outcome::Failed(_)
    ));
    assert!(
        !fx.path("out/rotto").exists(),
        "nessuna cartella a metà dopo un clone fallito"
    );
    assert!(skipped(
        &op(&RepoEntry::new(fx.path("x")), &Cancel::default(), &mut |_| {}),
        "URL"
    ));
}

#[test]
fn custom_commands() {
    let fx = Fixture::new();
    fx.init("r");
    let entry = RepoEntry::new(fx.path("r"));
    let ok = coordinated::command_op("echo ciao-harmonia".into(), None, Default::default());
    assert!(
        matches!(ok(&entry, &Cancel::default(), &mut |_| {}), Outcome::Ok(out) if out.contains("ciao-harmonia"))
    );

    let fail = coordinated::command_op("exit 3".into(), None, Default::default());
    assert!(
        matches!(fail(&entry, &Cancel::default(), &mut |_| {}), Outcome::Failed(out) if out.contains("codice di uscita 3"))
    );

    let long = if cfg!(windows) {
        "ping -n 30 127.0.0.1"
    } else {
        "sleep 30"
    };
    let op = coordinated::command_op(long.into(), None, Default::default());
    let cancel = Cancel::default();
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c2.cancel();
    });
    let started = Instant::now();
    assert!(skipped(&op(&entry, &cancel, &mut |_| {}), "annullato"));
    assert!(started.elapsed() < Duration::from_secs(10), "annullamento rapido");

    assert!(skipped(
        &ok(&RepoEntry::new(fx.path("manca")), &Cancel::default(), &mut |_| {}),
        "mancante"
    ));

    // Variabili del repo: arrivano al processo.
    let echo = if cfg!(windows) {
        "echo %HARMONIA_TEST_VAR%"
    } else {
        "echo $HARMONIA_TEST_VAR"
    };
    let setup = coordinated::RepoSetup {
        env: vec![("HARMONIA_TEST_VAR".to_owned(), "valore-42".to_owned())],
        commands: vec![harmonia_workspace::CustomCommand {
            name: "saluta".into(),
            command: "echo dal-repo".into(),
        }],
    };
    let setup = Arc::new(vec![(fx.path("r"), setup)]);
    let with_env = coordinated::command_op(echo.into(), None, Arc::clone(&setup));
    assert!(
        matches!(with_env(&entry, &Cancel::default(), &mut |_| {}), Outcome::Ok(out)
            if out.starts_with(&format!("HARMONIA_TEST_VAR=valore-42\n> {echo}\n"))
                && out.lines().nth(2).is_some_and(|l| l.trim() == "valore-42")),
        "traccia (variabili, comando) e poi l'output"
    );

    // Un comando del workspace con nome: il repo che ne ha uno proprio con lo stesso nome esegue il suo.
    let named = coordinated::command_op("echo dal-workspace".into(), Some("saluta".into()), setup);
    assert!(
        matches!(named(&entry, &Cancel::default(), &mut |_| {}), Outcome::Ok(out)
            if out.contains("dal-repo") && !out.contains("dal-workspace")),
    );
}

/// Un processo lasciato in background tiene aperto l'output: il comando finisce lo stesso quando esce la shell.
#[test]
fn a_background_child_does_not_keep_the_command_running() {
    use harmonia_workspace::command::{self, Output, Spec};
    let fx = Fixture::new();
    fx.init("r");
    let dir = fx.path("r");
    let line = if cfg!(windows) {
        "start /b ping -n 6 127.0.0.1 > nul & echo fatto"
    } else {
        "sleep 5 & echo fatto"
    };
    let spec = Spec {
        command: line,
        dir: &dir,
        env: &[],
        force_color: false,
    };
    let started = Instant::now();
    let result = command::run(&spec, None, &Cancel::default(), &Output::default());
    assert!(matches!(result, Ok(r) if r.output.contains("fatto")));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

/// Annullare termina anche i processi avviati dal comando, non solo la shell.
#[test]
fn cancelling_a_command_kills_its_children() {
    use harmonia_workspace::command::{self, Output, Spec};
    let fx = Fixture::new();
    fx.init("r");
    let dir = fx.path("r");
    // Il figlio scrive un file dopo ~3 s: se sopravvive all'annullamento, il file compare.
    let marker = dir.join("marker.txt");
    let line = if cfg!(windows) {
        "ping -n 4 127.0.0.1 > nul & echo x > marker.txt".to_owned()
    } else {
        "sh -c 'sleep 3; echo x > marker.txt'".to_owned()
    };
    let output = Output::default();
    let cancel = Cancel::default();
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        c2.cancel();
    });
    let spec = Spec {
        command: &line,
        dir: &dir,
        env: &[],
        force_color: false,
    };
    assert_eq!(
        command::run(&spec, None, &cancel, &output),
        Err(command::CommandError::Cancelled)
    );
    std::thread::sleep(Duration::from_secs(4));
    assert!(!marker.exists(), "il processo figlio è stato terminato");
}

/// M7: «Aggiungi remote» su più repo con esiti diversi; nessun errore ferma gli altri repo.
#[test]
fn add_remote_with_partial_failures() {
    let fx = Fixture::new();
    for name in ["ok", "has", "broken"] {
        cloned(&fx, name);
    }
    fx.git("", &["init", "-q", "--bare", "-b", "main", "forks/ok.git"]);
    fx.git("", &["init", "-q", "--bare", "-b", "main", "forks/has.git"]);
    fx.git("has", &["remote", "add", "fork", "altrove"]);
    let template = format!("{}/{{repo}}.git", fx.path("forks").display());
    let op = coordinated::add_remote_op(backend(), "fork".into(), template.clone(), true);

    let ok = run(&op, &fx, "ok");
    assert!(matches!(&ok, Outcome::Ok(t) if t.contains("ok.git")), "{ok:?}");
    assert_eq!(
        fx.git("ok", &["remote", "get-url", "fork"]).trim(),
        format!("{}/ok.git", fx.path("forks").display())
    );
    assert!(skipped(&run(&op, &fx, "has"), "già presente"));
    assert_eq!(
        fx.git("has", &["remote", "get-url", "fork"]).trim(),
        "altrove",
        "non sovrascritto"
    );
    // URL inesistente: il remote viene aggiunto, il fetch fallisce e lo dice.
    assert!(matches!(run(&op, &fx, "broken"), Outcome::Failed(_)));
    assert_eq!(fx.git("broken", &["remote"]), "fork\norigin\n");
    assert!(
        !matches!(run(&op, &fx, "manca"), Outcome::Ok(_)),
        "cartella assente"
    );

    let no_fetch = coordinated::add_remote_op(backend(), "altro".into(), "https://x/{name}".into(), false);
    assert!(matches!(run(&no_fetch, &fx, "ok"), Outcome::Ok(t) if t.contains("https://x/ok")));
}

/// Identità del workspace: scritta in `.git/config`, saltata se già uguale, ricevuta dai repo clonati.
#[test]
fn workspace_identity() {
    use harmonia_workspace::model::Identity;
    let fx = Fixture::new();
    cloned(&fx, "r");
    let id = Identity {
        name: "Grace Hopper".into(),
        email: "grace@example.com".into(),
    };
    let local = |repo: &str, key: &str| fx.git(repo, &["config", "--local", key]).trim().to_owned();

    let op = coordinated::identity_op(backend(), id.clone());
    assert!(
        matches!(run(&op, &fx, "r"), Outcome::Ok(t) if t.contains("Ada")),
        "il report dice cosa c'era"
    );
    assert_eq!(local("r", "user.name"), "Grace Hopper");
    assert_eq!(local("r", "user.email"), "grace@example.com");
    assert!(skipped(&run(&op, &fx, "r"), "già impostata"));

    let clone = coordinated::clone_op(backend(), Some(id));
    let mut entry = RepoEntry::new(fx.path("copia"));
    entry.url = Some(fx.path("r.git").to_string_lossy().into_owned());
    assert!(matches!(
        clone(&entry, &Cancel::default(), &mut |_| {}),
        Outcome::Ok(t) if t.contains("Grace")
    ));
    assert_eq!(local("copia", "user.email"), "grace@example.com");

    assert!(
        Identity {
            name: "A".into(),
            email: "a@b".into()
        }
        .is_valid()
    );
    assert!(
        !Identity {
            name: " ".into(),
            email: "a@b".into()
        }
        .is_valid()
    );
    assert!(
        !Identity {
            name: "A".into(),
            email: "ab".into()
        }
        .is_valid()
    );
}
