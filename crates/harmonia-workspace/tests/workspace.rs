//! Modello, scansione delle cartelle, manifest e persistenza dei workspace.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use harmonia_core::repo::Cancel;
use harmonia_workspace::model::same_path;
use harmonia_workspace::{RepoEntry, Workspace, WorkspaceList, manifest, scan};

fn mkdirs(root: &Path, dirs: &[&str]) {
    for d in dirs {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
}

fn names(root: &Path, repos: &[PathBuf]) -> Vec<String> {
    repos
        .iter()
        .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect()
}

#[test]
fn scan_finds_working_copies_and_skips_noise() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    mkdirs(
        root,
        &[
            "a/.git",
            "group/b/.git",
            "group/b/nested/.git",         // dentro un repo: non si scende
            "group/node_modules/pkg/.git", // cartella saltata
            ".hidden/c/.git",              // cartella nascosta
            "deep/1/2/3/4/too-deep/.git",  // oltre la profondità
            "mirror.git/objects",          // repo bare: escluso
            "mirror.git/refs",
        ],
    );
    std::fs::write(root.join("mirror.git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(root.join("worktree-link"), "").unwrap();
    std::fs::create_dir_all(root.join("wt")).unwrap();
    std::fs::write(root.join("wt/.git"), "gitdir: ../a/.git/worktrees/wt\n").unwrap(); // `.git` come file

    let found = scan::find_repos(root, scan::DEFAULT_DEPTH, &Cancel::default());
    assert_eq!(names(root, &found.repos), ["a", "group/b", "wt"]);
    assert!(!found.cancelled);

    let cancel = Cancel::default();
    cancel.cancel();
    assert!(scan::find_repos(root, scan::DEFAULT_DEPTH, &cancel).cancelled);
}

#[test]
fn manifest_resolves_paths_and_reports_missing_repos() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    mkdirs(root, &["services/orders/.git"]);
    let text = r#"
        [workspace]
        name = "ecommerce"
        root = "services"

        [[repo]]
        name = "orders"
        path = "orders"
        branch = "develop"
        tags = ["core"]

        [[repo]]
        url = "git@github.com:acme/payments.git"

        [[repo]]
        name = "fuori"
        url = "https://example.com/x/catalog"
        path = "../../elsewhere/catalog"
    "#;
    let m = manifest::parse(text, root).unwrap();
    assert_eq!(m.name, "ecommerce");
    let got: Vec<(String, bool)> = m.repos.iter().map(|r| (r.entry.name(), r.present)).collect();
    assert_eq!(
        got,
        [
            ("orders".into(), true),
            ("payments".into(), false),
            ("fuori".into(), false)
        ]
    );
    assert!(same_path(
        &m.repos[0].entry.path,
        &root.join("services").join("orders")
    ));
    assert!(
        same_path(&m.repos[1].entry.path, &root.join("services").join("payments")),
        "cartella dal nome dell'URL"
    );
    assert!(
        same_path(
            &m.repos[2].entry.path,
            &root.parent().unwrap().join("elsewhere").join("catalog")
        ),
        "`..` risolti"
    );
    assert_eq!(m.repos[0].entry.branch.as_deref(), Some("develop"));
    assert_eq!(m.repos[0].entry.tags, ["core"]);

    let ws = m.to_workspace();
    assert_eq!((ws.name.as_str(), ws.repos.len()), ("ecommerce", 3));
}

#[test]
fn manifest_errors_are_explicit() {
    let base = Path::new(".");
    assert!(
        manifest::parse("[workspace]\nname='x'\n[[repo]]\nname='senza dove'\n", base).is_err(),
        "né path né url"
    );
    assert!(
        manifest::parse("[workspace]\nname='x'\nrooot='.'\n", base).is_err(),
        "refuso in una chiave"
    );
    assert!(
        manifest::parse("[[repo]]\npath='a'\n", base).is_err(),
        "manca [workspace]"
    );
}

#[test]
fn workspace_deduplicates_repos_by_path() {
    let mut ws = Workspace::new("w");
    let a = RepoEntry::new(PathBuf::from("C:/dev/a"));
    assert_eq!(ws.add_repos([a.clone(), RepoEntry::new("C:/dev/b".into())]), 2);
    // Stesso percorso scritto diversamente (separatori, barra finale; maiuscole dove il FS non le distingue).
    let mut variants = vec![RepoEntry::new("C:/dev/a/".into())];
    if cfg!(any(windows, target_os = "macos")) {
        variants.push(RepoEntry::new("C:/DEV/A".into()));
    }
    // `\` separa i percorsi solo su Windows: su macOS e Linux è un carattere valido in un nome.
    if cfg!(windows) {
        variants.push(RepoEntry::new("C:\\dev\\a".into()));
    }
    assert_eq!(ws.add_repos(variants), 0);
    assert!(ws.remove_repo(Path::new("C:/dev/a")));
    assert!(!ws.contains(Path::new("C:/dev/a")));
    assert_ne!(Workspace::new("x").id, Workspace::new("x").id, "id unici");
}

#[test]
fn workspace_list_roundtrip_and_corrupt_file_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspaces.toml");
    assert_eq!(WorkspaceList::load(&path).0, WorkspaceList::default());

    let mut ws = Workspace::new("piattaforma");
    ws.identity = Some(harmonia_workspace::model::Identity {
        name: "Ada".into(),
        email: "ada@example.com".into(),
    });
    let mut entry = RepoEntry::new(dir.path().join("orders"));
    entry.alias = Some("ordini".into());
    entry.tags = vec!["core".into()];
    ws.add_repos([entry]);
    ws.tools.env.push(harmonia_workspace::EnvVar {
        name: "JAVA_HOME".into(),
        value: "C:/jdk21".into(),
    });
    ws.tools.commands.push(harmonia_workspace::CustomCommand {
        name: "build".into(),
        command: "mvn -q package".into(),
    });
    let mut list = WorkspaceList {
        workspaces: vec![ws.clone()],
        ..WorkspaceList::default()
    };
    let repo_tools = harmonia_workspace::Tools {
        env: vec![harmonia_workspace::EnvVar {
            name: "PATH".into(),
            value: "${JAVA_HOME}/bin;${PATH}".into(),
        }],
        ..Default::default()
    };
    list.set_repo_tools(&dir.path().join("orders"), repo_tools.clone());
    assert_eq!(list.repo_tools(&dir.path().join("orders")), Some(&repo_tools));
    list.global_env.push(harmonia_workspace::EnvVar {
        name: "TOKEN".into(),
        value: "abc".into(),
    });
    assert!(list.add_single(dir.path().join("dotfiles")));
    assert!(!list.add_single(dir.path().join("dotfiles")), "niente doppioni");
    list.save(&path).unwrap();
    assert_eq!(WorkspaceList::load(&path).0, list);
    assert_eq!(list.get(&ws.id).unwrap().repos[0].name(), "ordini");

    // File scritto prima dell'identità dei workspace: si legge, senza identità.
    std::fs::write(
        &path,
        "[[workspace]]
id = \"ws-1\"
name = \"vecchio\"
",
    )
    .unwrap();
    let old = WorkspaceList::load(&path).0;
    assert_eq!(old.workspaces[0].name, "vecchio");
    assert_eq!(old.workspaces[0].identity, None);
    assert!(old.workspaces[0].tools.is_empty() && old.repo_tools.is_empty() && old.global_env.is_empty());

    std::fs::write(&path, "[[workspace]]\nid = 42\n").unwrap();
    assert_eq!(
        WorkspaceList::load(&path).0,
        WorkspaceList::default(),
        "file non valido → vuoto"
    );
    assert!(
        path.with_extension("toml.bak").exists(),
        "copia di sicurezza del file rotto"
    );
}
