//! Operazioni che modificano il repository, tutte con la CLI `git`: rispettano hook, firme, filtri di fine riga e
//! la configurazione dell'utente esattamente come dal terminale.
//!
//! I percorsi passano come pathspec `:(literal)`, così un file chiamato `*.rs` o `[a].txt` non viene espanso.

use std::path::Path;
use std::time::Duration;

use harmonia_core::diff::FileDiff;
use harmonia_core::patch::{FilePatch, new_file_patch, parse_git_diff};
use harmonia_core::repo::{
    Cancel, CommitOptions, GitPath, Head, PatchTarget, Progress, PullMode, PullOptions, PushOptions,
    RemoteTarget, RepoHandle,
};

use crate::GitError;
use crate::cli::{run, run_local};

fn work_dir(repo: &RepoHandle) -> Result<&Path, GitError> {
    repo.work_dir
        .as_deref()
        .ok_or_else(|| GitError::Command(harmonia_i18n::tr().err_bare_repo().into()))
}

fn literal(path: &GitPath) -> String {
    format!(":(literal){}", path.display())
}

/// `git <args> -- <percorsi>` in un'unica chiamata.
fn with_paths(dir: &Path, args: &[&str], paths: &[GitPath]) -> Result<(), GitError> {
    if paths.is_empty() {
        return Ok(());
    }
    let specs: Vec<String> = paths.iter().map(literal).collect();
    let mut all: Vec<&str> = args.to_vec();
    all.push("--");
    all.extend(specs.iter().map(String::as_str));
    run_local(dir, &all, None).map(|_| ())
}

/// Diff di un file della working copy: `staged` = HEAD → index, altrimenti index → file.
pub(crate) fn working_patch(
    repo: &RepoHandle,
    path: &GitPath,
    staged: bool,
    untracked: bool,
    options: &harmonia_core::diff::DiffOptions,
) -> Result<FilePatch, GitError> {
    let dir = work_dir(repo)?;
    if untracked {
        let full = dir.join(path.display().as_ref());
        if full.is_dir() {
            return Ok(FilePatch {
                binary: true,
                ..FilePatch::default()
            });
        }
        let meta = std::fs::metadata(&full).map_err(|e| GitError::Status(e.to_string()))?;
        if meta.len() > FileDiff::MAX_BYTES {
            return Ok(FilePatch {
                binary: true,
                ..FilePatch::default()
            });
        }
        let data = std::fs::read(&full).map_err(|e| GitError::Status(e.to_string()))?;
        if data[..data.len().min(8000)].contains(&0) {
            return Ok(FilePatch {
                binary: true,
                ..FilePatch::default()
            });
        }
        return Ok(new_file_patch(path, &data));
    }
    let spec = literal(path);
    let context = format!("-U{}", options.context.clamp(1, 10));
    let mut args = vec![
        "-c",
        "core.quotepath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        context.as_str(),
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    if staged {
        args.push("--cached");
    }
    if options.ignore_whitespace {
        args.push("--ignore-all-space");
    }
    args.extend(["--", spec.as_str()]);
    let out = run_local(dir, &args, None)?;
    parse_git_diff(&out).map_err(|e| GitError::Status(e.to_string()))
}

pub(crate) fn stage(repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError> {
    // `-A`: anche le cancellazioni.
    with_paths(work_dir(repo)?, &["add", "-A"], paths)
}

pub(crate) fn unstage(repo: &RepoHandle, head: &Head, paths: &[GitPath]) -> Result<(), GitError> {
    let dir = work_dir(repo)?;
    match head {
        // Senza commit non c'è un HEAD a cui tornare: si tolgono le voci dall'index.
        Head::Unborn { .. } => with_paths(dir, &["rm", "--cached", "-r", "-q"], paths),
        _ => with_paths(dir, &["reset", "-q"], paths),
    }
}

pub(crate) fn discard(repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError> {
    with_paths(work_dir(repo)?, &["checkout"], paths)
}

pub(crate) fn remove_untracked(repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError> {
    // `-d` per le cartelle non tracciate; mai `-x`: i file ignorati restano.
    with_paths(work_dir(repo)?, &["clean", "-f", "-d", "-q"], paths)
}

pub(crate) fn apply_patch(repo: &RepoHandle, patch: Vec<u8>, target: PatchTarget) -> Result<(), GitError> {
    let mut args = vec!["apply", "--whitespace=nowarn"];
    match target {
        PatchTarget::Stage => args.push("--cached"),
        PatchTarget::Unstage => args.extend(["--cached", "--reverse"]),
        PatchTarget::Discard => args.push("--reverse"),
    }
    args.push("-");
    run_local(work_dir(repo)?, &args, Some(patch)).map(|_| ())
}

pub(crate) fn commit(repo: &RepoHandle, message: &str, options: CommitOptions) -> Result<(), GitError> {
    let dir = work_dir(repo)?;
    // Il messaggio passa da un file nella cartella .git: niente limiti di lunghezza della riga di comando.
    let file = repo.git_dir.join("HARMONIA_COMMIT_MSG");
    std::fs::write(&file, message).map_err(|e| GitError::Command(e.to_string()))?;
    let file_arg = file.to_string_lossy().into_owned();
    // `whitespace`: toglie solo spazi in eccesso; le righe che iniziano con `#` (es. "#123") restano.
    let mut args = vec!["commit", "--cleanup=whitespace", "-F", file_arg.as_str()];
    if options.amend {
        args.push("--amend");
    }
    if options.signoff {
        args.push("--signoff");
    }
    let result = run_local(dir, &args, None).map(|_| ());
    let _ = std::fs::remove_file(&file);
    result
}

pub(crate) fn checkout(repo: &RepoHandle, branch: &str) -> Result<(), GitError> {
    run_local(work_dir(repo)?, &["switch", branch], None).map(|_| ())
}

pub(crate) fn create_branch(
    repo: &RepoHandle,
    name: &str,
    start: Option<&str>,
    checkout: bool,
) -> Result<(), GitError> {
    let mut args = if checkout {
        vec!["switch", "-c", name]
    } else {
        vec!["branch", name]
    };
    args.extend(start);
    run_local(&repo_dir(repo), &args, None).map(|_| ())
}

pub(crate) fn rename_branch(repo: &RepoHandle, old: &str, new: &str) -> Result<(), GitError> {
    run_local(&repo_dir(repo), &["branch", "-m", old, new], None).map(|_| ())
}

pub(crate) fn delete_branch(repo: &RepoHandle, name: &str, force: bool) -> Result<(), GitError> {
    let flag = if force { "-D" } else { "-d" };
    run_local(&repo_dir(repo), &["branch", flag, name], None).map(|_| ())
}

pub(crate) fn checkout_remote_branch(repo: &RepoHandle, remote_branch: &str) -> Result<(), GitError> {
    run_local(&repo_dir(repo), &["switch", "--track", remote_branch], None).map(|_| ())
}

pub(crate) fn add_remote(repo: &RepoHandle, name: &str, url: &str) -> Result<(), GitError> {
    run_local(&repo_dir(repo), &["remote", "add", "--", name, url], None).map(|_| ())
}

pub(crate) fn rename_remote(repo: &RepoHandle, old: &str, new: &str) -> Result<(), GitError> {
    run_local(&repo_dir(repo), &["remote", "rename", "--", old, new], None).map(|_| ())
}

pub(crate) fn set_remote_url(repo: &RepoHandle, name: &str, url: &str, push: bool) -> Result<(), GitError> {
    let mut args = vec!["remote", "set-url"];
    if push {
        args.push("--push");
    }
    args.extend(["--", name, url]);
    run_local(&repo_dir(repo), &args, None).map(|_| ())
}

pub(crate) fn remove_remote(repo: &RepoHandle, name: &str) -> Result<(), GitError> {
    run_local(&repo_dir(repo), &["remote", "remove", "--", name], None).map(|_| ())
}

/// Cartella da cui lanciare `git config`: il repository per l'ambito locale; per quello globale basta una
/// cartella qualsiasi.
fn config_dir(repo: Option<&RepoHandle>, scope: crate::ConfigScope) -> Result<std::path::PathBuf, GitError> {
    match (scope, repo) {
        (_, Some(r)) => Ok(repo_dir(r)),
        (crate::ConfigScope::Global, None) => Ok(std::env::temp_dir()),
        (crate::ConfigScope::Local, None) => Err(GitError::Command(
            harmonia_i18n::tr().err_config_needs_repo().into(),
        )),
    }
}

fn scope_flag(scope: crate::ConfigScope) -> &'static str {
    match scope {
        crate::ConfigScope::Global => "--global",
        crate::ConfigScope::Local => "--local",
    }
}

pub(crate) fn config_get(
    repo: Option<&RepoHandle>,
    scope: crate::ConfigScope,
    key: &str,
) -> Result<Option<String>, GitError> {
    // `--default ""`: una chiave assente dà una riga vuota invece del codice d'uscita 1.
    let out = run_local(
        &config_dir(repo, scope)?,
        &["config", scope_flag(scope), "--default", "", "--get", key],
        None,
    )?;
    let value = String::from_utf8_lossy(&out)
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    Ok((!value.is_empty()).then_some(value))
}

pub(crate) fn config_set(
    repo: Option<&RepoHandle>,
    scope: crate::ConfigScope,
    key: &str,
    value: &str,
) -> Result<(), GitError> {
    let dir = config_dir(repo, scope)?;
    if value.is_empty() {
        if config_get(repo, scope, key)?.is_none() {
            return Ok(());
        }
        return run_local(&dir, &["config", scope_flag(scope), "--unset-all", key], None).map(|_| ());
    }
    run_local(&dir, &["config", scope_flag(scope), key, value], None).map(|_| ())
}

fn repo_dir(repo: &RepoHandle) -> std::path::PathBuf {
    repo.work_dir.clone().unwrap_or_else(|| repo.git_dir.clone())
}

fn check_target(target: &RemoteTarget) -> Result<(), GitError> {
    let bad = |s: &str| {
        s.is_empty() || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control())
    };
    if bad(&target.remote) || bad(&target.branch) || target.branch.contains(':') {
        return Err(GitError::Command(
            harmonia_i18n::tr().err_invalid_target(&target.full_name()),
        ));
    }
    Ok(())
}

pub(crate) fn pull(
    repo: &RepoHandle,
    options: &PullOptions,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    let flag = match options.mode {
        PullMode::Merge => "--no-rebase",
        PullMode::Rebase => "--rebase",
        PullMode::FastForwardOnly => "--ff-only",
    };
    let dir = work_dir(repo)?;
    let mut args = vec!["pull", "--progress", flag];
    if let Some(source) = &options.source {
        check_target(source)?;
        args.extend([source.remote.as_str(), source.branch.as_str()]);
    }
    run(dir, &args, timeout, cancel, progress)?;
    if options.set_upstream
        && let Some(source) = &options.source
    {
        let upstream = format!("--set-upstream-to={}", source.full_name());
        run_local(dir, &["branch", &upstream], None)?;
    }
    Ok(())
}

pub(crate) fn push(
    repo: &RepoHandle,
    options: &PushOptions,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    let mut args = vec!["push", "--progress"];
    if options.force_with_lease {
        args.push("--force-with-lease");
    }
    let refspec;
    if let Some(target) = &options.target {
        check_target(target)?;
        if options.set_upstream {
            args.push("-u");
        }
        refspec = format!("HEAD:refs/heads/{}", target.branch);
        args.extend(["--", target.remote.as_str(), refspec.as_str()]);
    }
    run(&repo_dir(repo), &args, timeout, cancel, progress).map(|_| ())
}

pub(crate) fn create_tag(
    repo: &RepoHandle,
    name: &str,
    message: Option<&str>,
    target: Option<&str>,
) -> Result<(), GitError> {
    let dir = repo_dir(repo);
    match message.map(str::trim).filter(|m| !m.is_empty()) {
        // Annotato: il messaggio passa da un file come per i commit.
        Some(msg) => {
            let file = repo.git_dir.join("HARMONIA_TAG_MSG");
            std::fs::write(&file, msg).map_err(|e| GitError::Command(e.to_string()))?;
            let file_arg = file.to_string_lossy().into_owned();
            let mut args = vec!["tag", "-a", "-F", file_arg.as_str(), "--", name];
            args.extend(target);
            let result = run_local(&dir, &args, None).map(|_| ());
            let _ = std::fs::remove_file(&file);
            result
        }
        None => {
            let mut args = vec!["tag", "--", name];
            args.extend(target);
            run_local(&dir, &args, None).map(|_| ())
        }
    }
}

pub(crate) fn delete_tag(repo: &RepoHandle, name: &str) -> Result<(), GitError> {
    run_local(&repo_dir(repo), &["tag", "-d", "--", name], None).map(|_| ())
}

pub(crate) fn delete_remote_tag(
    repo: &RepoHandle,
    remote: &str,
    tag: &str,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    let refspec = format!("refs/tags/{tag}");
    run(
        &repo_dir(repo),
        &["push", "--progress", "--delete", remote, refspec.as_str()],
        timeout,
        cancel,
        progress,
    )
    .map(|_| ())
}

pub(crate) fn push_tag(
    repo: &RepoHandle,
    remote: &str,
    tag: &str,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    let refspec = format!("refs/tags/{tag}");
    run(
        &repo_dir(repo),
        &["push", "--progress", remote, refspec.as_str()],
        timeout,
        cancel,
        progress,
    )
    .map(|_| ())
}

/// `git clone` in `dest` (che non deve esistere o essere vuota). Una cartella lasciata a metà da un clone
/// fallito o annullato viene rimossa.
pub(crate) fn clone(
    url: &str,
    dest: &Path,
    branch: Option<&str>,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    let parent = dest
        .parent()
        .ok_or_else(|| GitError::Command(harmonia_i18n::tr().err_invalid_destination().into()))?;
    std::fs::create_dir_all(parent).map_err(|e| GitError::Command(e.to_string()))?;
    let existed = dest.exists();
    let dest_arg = dest.to_string_lossy().into_owned();
    let mut args = vec!["clone", "--progress"];
    if let Some(b) = branch {
        args.extend(["--branch", b]);
    }
    args.extend(["--", url, dest_arg.as_str()]);
    let result = run(parent, &args, timeout, cancel, progress).map(|_| ());
    if result.is_err() && !existed && dest.exists() {
        let _ = std::fs::remove_dir_all(dest);
    }
    result
}
