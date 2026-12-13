//! Operazioni che modificano il repository, tutte con la CLI `git`: rispettano hook, firme, filtri di fine riga e
//! la configurazione dell'utente esattamente come dal terminale.
//!
//! I percorsi passano come pathspec `:(literal)`, così un file chiamato `*.rs` o `[a].txt` non viene espanso.

use std::path::Path;
use std::time::Duration;

use harmonia_core::diff::FileDiff;
use harmonia_core::patch::{FilePatch, FolderEntry, Whole, new_file_patch, parse_git_diff};
use harmonia_core::repo::{
    BranchPair, Cancel, CommitOptions, GitPath, Head, PatchTarget, Progress, PullMode, PullOptions,
    PushOptions, RemoteTarget, RepoHandle,
};

use crate::GitError;
use crate::cli::{run, run_local};

fn work_dir(repo: &RepoHandle) -> Result<&Path, GitError> {
    repo.work_dir
        .as_deref()
        .ok_or_else(|| GitError::Command(harmonia_i18n::tr().err_bare_repo().into()))
}

/// Messaggi recenti letti per gli aiuti al commit.
const RECENT_MESSAGES: usize = 30;
/// Commit esaminati per proporre i co-autori.
const CO_AUTHOR_COMMITS: usize = 1000;

pub(crate) fn commit_helpers(repo: &RepoHandle) -> Result<crate::CommitHelpers, GitError> {
    let dir = work_dir(repo)?;
    let text = |args: &[&str]| {
        run_local(dir, args, None)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
            .ok()
    };
    // In un repo senza commit `git log` fallisce: nessun messaggio, nessun co-autore.
    let recent_n = format!("-n{RECENT_MESSAGES}");
    let mut recent: Vec<String> = Vec::new();
    for message in text(&["log", recent_n.as_str(), "--no-merges", "--format=%B%x00", "HEAD"])
        .unwrap_or_default()
        .split('\0')
        .map(str::trim)
        .filter(|m| !m.is_empty())
    {
        if !recent.iter().any(|r| r == message) {
            recent.push(message.to_owned());
        }
    }

    // `Nome <email> data fuso`: l'utente non si propone come co-autore di sé stesso.
    let me = text(&["var", "GIT_COMMITTER_IDENT"])
        .and_then(|ident| Some(ident.split_once('<')?.1.split_once('>')?.0.to_lowercase()));
    let authors_n = format!("-n{CO_AUTHOR_COMMITS}");
    let mut seen = std::collections::HashSet::new();
    let co_authors = text(&["log", authors_n.as_str(), "--format=%an%x00%ae", "HEAD"])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (name, email) = line.split_once('\0')?;
            let key = email.trim().to_lowercase();
            (!key.is_empty() && me.as_ref() != Some(&key) && seen.insert(key))
                .then(|| format!("{} <{}>", name.trim(), email.trim()))
        })
        .collect();

    Ok(crate::CommitHelpers { recent, co_authors })
}

pub(crate) fn commit_template(repo: &RepoHandle) -> Result<Option<String>, GitError> {
    let dir = work_dir(repo)?;
    // Chiave assente: git esce con codice 1, cioè nessun modello.
    let Ok(path) = run_local(dir, &["config", "--path", "--get", "commit.template"], None) else {
        return Ok(None);
    };
    let template = Some(dir.join(String::from_utf8_lossy(&path).trim()))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|t| {
            t.lines()
                .filter(|l| !l.starts_with('#'))
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
                .trim_end()
                .to_owned()
        })
        .filter(|t| !t.trim().is_empty());
    Ok(template)
}

pub(crate) fn literal(path: &GitPath) -> String {
    format!(":(literal){}", path.display())
}

/// Byte di percorsi passati al massimo sulla riga di comando: Windows ne accetta una di 32767 caratteri.
const MAX_ARG_BYTES: usize = 16_000;

/// `git <args> -- <percorsi>` in un'unica chiamata. Molti percorsi non starebbero sulla riga di comando: passano
/// dallo standard input (`--pathspec-from-file`, git 2.26).
pub(crate) fn with_paths(dir: &Path, args: &[&str], paths: &[GitPath]) -> Result<(), GitError> {
    if paths.is_empty() {
        return Ok(());
    }
    let specs: Vec<String> = paths.iter().map(literal).collect();
    let mut all: Vec<&str> = args.to_vec();
    if specs.iter().map(|s| s.len() + 1).sum::<usize>() > MAX_ARG_BYTES {
        all.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        return run_local(dir, &all, Some(specs.join("\0").into_bytes())).map(|_| ());
    }
    all.push("--");
    all.extend(specs.iter().map(String::as_str));
    run_local(dir, &all, None).map(|_| ())
}

/// Divide i percorsi in gruppi che stanno sulla riga di comando, per i comandi senza `--pathspec-from-file`.
fn batches(paths: &[GitPath]) -> Vec<&[GitPath]> {
    let mut out = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        let len = literal(path).len() + 1;
        if i > start && size + len > MAX_ARG_BYTES {
            out.push(&paths[start..i]);
            (start, size) = (i, 0);
        }
        size += len;
    }
    if start < paths.len() {
        out.push(&paths[start..]);
    }
    out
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
            let whole = if full.join(".git").exists() {
                Whole::NestedRepo
            } else {
                untracked_folder(dir, path)?
            };
            return Ok(FilePatch::whole(whole));
        }
        let meta = std::fs::metadata(&full).map_err(GitError::status)?;
        if meta.len() > FileDiff::MAX_BYTES && !options.ignore_size_limit {
            return Ok(FilePatch::whole(Whole::TooLarge { size: meta.len() }));
        }
        let data = std::fs::read(&full).map_err(GitError::status)?;
        if data[..data.len().min(8000)].contains(&0) {
            return Ok(FilePatch::whole(Whole::Binary));
        }
        return Ok(new_file_patch(path, &data));
    }
    git_diff(dir, &[path], staged, options)
}

fn git_diff(
    dir: &Path,
    paths: &[&GitPath],
    staged: bool,
    options: &harmonia_core::diff::DiffOptions,
) -> Result<FilePatch, GitError> {
    let specs: Vec<String> = paths.iter().map(|p| literal(p)).collect();
    let context = format!("-U{}", options.context.clamp(1, 10));
    let mut args = vec![
        "-c",
        "core.quotepath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        if paths.len() > 1 {
            "--find-renames"
        } else {
            "--no-renames"
        },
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
    args.push("--");
    args.extend(specs.iter().map(String::as_str));
    let out = run_local(dir, &args, None)?;
    parse_git_diff(&out).map_err(GitError::status)
}

/// Diff in stage di un file rinominato: solo le righe cambiate rispetto a `from`, non il file intero come aggiunto.
pub(crate) fn renamed_patch(
    repo: &RepoHandle,
    from: &GitPath,
    path: &GitPath,
    options: &harmonia_core::diff::DiffOptions,
) -> Result<FilePatch, GitError> {
    let dir = work_dir(repo)?;
    match git_diff(dir, &[from, path], true, options) {
        Ok(mut patch) if patch.header.iter().any(|l| l.starts_with(b"rename to ")) => {
            patch.forget_rename();
            Ok(patch)
        }
        // Git non vede la rinomina (altra soglia di somiglianza): due file nello stesso output, o uno solo.
        _ => git_diff(dir, &[path], true, options),
    }
}

/// File non tracciati e non ignorati di una cartella non tracciata, cioè quelli che `git add` aggiungerebbe. Git
/// scorre comunque tutta la cartella; se ne tengono i primi [`Whole::FOLDER_LIMIT`]. Un repository annidato compare
/// come `cartella/`.
fn untracked_folder(dir: &Path, path: &GitPath) -> Result<Whole, GitError> {
    let folder = path.display();
    let spec = format!(":(literal){}/", folder.trim_end_matches('/'));
    let out = run_local(
        dir,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            spec.as_str(),
        ],
        None,
    )?;
    let mut names = out.split(|&b| b == 0).filter(|n| !n.is_empty());
    let files: Vec<FolderEntry> = names
        .by_ref()
        .take(Whole::FOLDER_LIMIT)
        .map(|name| {
            let repo = name.ends_with(b"/");
            let path = GitPath::new(name.strip_suffix(b"/").unwrap_or(name).to_vec());
            let size = (!repo)
                .then(|| std::fs::metadata(dir.join(path.display().as_ref())).ok())
                .flatten()
                .map(|m| m.len());
            FolderEntry { path, size, repo }
        })
        .collect();
    Ok(Whole::Folder {
        files,
        more: names.count(),
    })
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
    let dir = work_dir(repo)?;
    batches(paths)
        .into_iter()
        .try_for_each(|batch| with_paths(dir, &["clean", "-f", "-d", "-q"], batch))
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

/// Esegue `run` con il messaggio in un file temporaneo `name` nella cartella .git: niente limiti di lunghezza della
/// riga di comando.
fn with_message_file(
    repo: &RepoHandle,
    name: &str,
    message: &str,
    run: impl FnOnce(&str) -> Result<Vec<u8>, GitError>,
) -> Result<(), GitError> {
    let file = repo.git_dir.join(name);
    std::fs::write(&file, message).map_err(GitError::command)?;
    let result = run(&file.to_string_lossy());
    let _ = std::fs::remove_file(&file);
    result.map(|_| ())
}

pub(crate) fn commit(repo: &RepoHandle, message: &str, options: CommitOptions) -> Result<(), GitError> {
    let dir = work_dir(repo)?;
    with_message_file(repo, "HARMONIA_COMMIT_MSG", message, |file| {
        // `whitespace`: toglie solo spazi in eccesso; le righe che iniziano con `#` (es. "#123") restano.
        let mut args = vec!["commit", "--cleanup=whitespace", "-F", file];
        if options.amend {
            args.push("--amend");
        }
        if options.signoff {
            args.push("--signoff");
        }
        run_local(dir, &args, None)
    })
}

pub(crate) fn checkout(repo: &RepoHandle, branch: &str) -> Result<(), GitError> {
    run_local(work_dir(repo)?, &["switch", branch], None).map(|_| ())
}

/// `git switch` accetta un tag solo con `--detach`. Il nome completo evita un branch che si chiama come il tag.
pub(crate) fn checkout_tag(repo: &RepoHandle, tag: &str) -> Result<(), GitError> {
    let reference = format!("refs/tags/{tag}");
    run_local(work_dir(repo)?, &["switch", "--detach", &reference], None).map(|_| ())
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

pub(crate) fn checkout_remote_branch(
    repo: &RepoHandle,
    remote_branch: &str,
    local: &str,
) -> Result<(), GitError> {
    run_local(
        &repo_dir(repo),
        &["switch", "--track", "-c", local, remote_branch],
        None,
    )
    .map(|_| ())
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

fn check_pairs(remote: &str, branches: &[BranchPair]) -> Result<(), GitError> {
    for b in branches {
        check_target(&RemoteTarget::new(remote, b.remote_branch.as_str()))?;
        check_target(&RemoteTarget::new(remote, b.local.as_str()))?;
    }
    Ok(())
}

/// Dopo push o fetch il ref di tracking esiste: imposta gli upstream richiesti.
fn set_upstreams(dir: &Path, remote: &str, branches: &[BranchPair]) -> Result<(), GitError> {
    for b in branches.iter().filter(|b| b.set_upstream) {
        let upstream = format!("--set-upstream-to={remote}/{}", b.remote_branch);
        run_local(dir, &["branch", &upstream, "--", &b.local], None)?;
    }
    Ok(())
}

pub(crate) fn push_branches(
    repo: &RepoHandle,
    remote: &str,
    branches: &[BranchPair],
    force_with_lease: bool,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    check_pairs(remote, branches)?;
    let refspecs: Vec<String> = branches
        .iter()
        .map(|b| format!("refs/heads/{}:refs/heads/{}", b.local, b.remote_branch))
        .collect();
    let mut args = vec!["push", "--progress"];
    if force_with_lease {
        args.push("--force-with-lease");
    }
    args.extend(["--", remote]);
    args.extend(refspecs.iter().map(String::as_str));
    let dir = repo_dir(repo);
    run(&dir, &args, timeout, cancel, progress)?;
    set_upstreams(&dir, remote, branches)
}

pub(crate) fn fast_forward_branches(
    repo: &RepoHandle,
    remote: &str,
    branches: &[BranchPair],
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    check_pairs(remote, branches)?;
    // Senza `+`: git aggiorna il branch locale solo in fast-forward e rifiuta di toccare quello estratto.
    let refspecs: Vec<String> = branches
        .iter()
        .map(|b| format!("refs/heads/{}:refs/heads/{}", b.remote_branch, b.local))
        .collect();
    let mut args = vec!["fetch", "--progress", "--", remote];
    args.extend(refspecs.iter().map(String::as_str));
    let dir = repo_dir(repo);
    // I ref di tracking `remote/branch` vengono aggiornati da git insieme (aggiornamento opportunistico).
    run(&dir, &args, timeout, cancel, progress)?;
    set_upstreams(&dir, remote, branches)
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
        Some(msg) => with_message_file(repo, "HARMONIA_TAG_MSG", msg, |file| {
            let mut args = vec!["tag", "-a", "-F", file, "--", name];
            args.extend(target);
            run_local(&dir, &args, None)
        }),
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
    send_tag(repo, &["--delete", remote], tag, timeout, cancel, progress)
}

pub(crate) fn push_tag(
    repo: &RepoHandle,
    remote: &str,
    tag: &str,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    send_tag(repo, &[remote], tag, timeout, cancel, progress)
}

/// `git push <args> refs/tags/<tag>`.
fn send_tag(
    repo: &RepoHandle,
    args: &[&str],
    tag: &str,
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), GitError> {
    let refspec = format!("refs/tags/{tag}");
    let args = [&["push", "--progress"][..], args, &[refspec.as_str()]].concat();
    run(&repo_dir(repo), &args, timeout, cancel, progress).map(|_| ())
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
    std::fs::create_dir_all(parent).map_err(GitError::command)?;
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
