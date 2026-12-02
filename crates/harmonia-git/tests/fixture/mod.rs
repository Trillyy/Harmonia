//! Repository di prova creati con la CLI `git` in cartelle temporanee.
//!
//! Git viene isolato dalla configurazione dell'utente e di sistema (`GIT_CONFIG_GLOBAL` vuoto,
//! `GIT_CONFIG_NOSYSTEM`), con identità e date fisse e `core.autocrlf=false`, così i test sono riproducibili
//! su qualsiasi macchina e in CI.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)] // helper condivisi tra file di test.

use std::path::{Path, PathBuf};
use std::process::Command;

use harmonia_core::Oid;
use harmonia_core::repo::RepoHandle;
use harmonia_git::{GitBackend, GixBackend};

pub struct Fixture {
    pub dir: tempfile::TempDir,
    global_config: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let global_config = dir.path().join("empty-gitconfig");
        std::fs::write(&global_config, "").unwrap();
        Self { dir, global_config }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// Esegue `git args` in `dir` (relativa alla fixture) e restituisce lo stdout. Panico se fallisce.
    pub fn git(&self, dir: &str, args: &[&str]) -> String {
        let out = self.git_raw(dir, args);
        assert!(
            out.status.success(),
            "git {args:?} fallito:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Come [`Fixture::git`] ma senza pretendere il successo (es. un merge con conflitti).
    pub fn git_raw(&self, dir: &str, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(self.path(dir))
            .env("GIT_CONFIG_GLOBAL", &self.global_config)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.com")
            .env("GIT_AUTHOR_DATE", "2026-01-02T03:04:05+0100")
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.com")
            .env("GIT_COMMITTER_DATE", "2026-01-02T03:04:05+0100")
            .output()
            .expect("git non trovato nel PATH")
    }

    /// `git init` di un repo con branch `main`.
    pub fn init(&self, name: &str) {
        std::fs::create_dir_all(self.path(name)).unwrap();
        self.git(name, &["init", "-q", "-b", "main"]);
        self.configure(name);
    }

    /// `git clone` di `src` in `dst`, configurato come un repo di [`Fixture::init`].
    pub fn clone(&self, src: &str, dst: &str) {
        self.git("", &["clone", "-q", src, dst]);
        self.configure(dst);
    }

    /// L'identità va nella config del repo, non solo nelle variabili d'ambiente: i commit creati dal
    /// backend (merge, rebase, cherry-pick, revert, pull) non le ricevono, e su una macchina senza
    /// `user.name`/`user.email` globali (la CI) fallirebbero.
    fn configure(&self, repo: &str) {
        self.git(repo, &["config", "core.autocrlf", "false"]);
        self.git(repo, &["config", "user.name", "Ada"]);
        self.git(repo, &["config", "user.email", "ada@example.com"]);
    }

    pub fn write(&self, rel: &str, content: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    pub fn commit_all(&self, repo: &str, message: &str) -> Oid {
        self.git(repo, &["add", "-A"]);
        self.git(repo, &["commit", "-q", "-m", message]);
        self.rev(repo, "HEAD")
    }

    pub fn rev(&self, repo: &str, rev: &str) -> Oid {
        let hex = self.git(repo, &["rev-parse", rev]);
        let hex = hex.trim();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        Oid::from_bytes(&bytes).unwrap()
    }

    pub fn open(&self, repo: &str) -> (GixBackend, RepoHandle) {
        let backend = GixBackend::without_index_refresh();
        let handle = backend.open(&self.path(repo)).unwrap();
        (backend, handle)
    }
}

pub fn exists(p: &Path) -> bool {
    p.exists()
}
