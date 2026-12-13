//! Operazioni avanzate con la CLI `git`: merge, rebase, cherry-pick, revert (con continua/annulla/salta), risoluzione
//! dei conflitti, stash, history di un file e blame.
//!
//! Un conflitto non è un errore: l'operazione si ferma, resta "in corso" nel repository e l'esito è
//! [`Integration::Conflicts`]. Si distingue da un errore vero rileggendo lo stato dopo un'uscita non riuscita.

use std::time::Duration;

use harmonia_core::Oid;
use harmonia_core::repo::{
    BisectMark, BisectStep, BlameLine, Cancel, CommitSummary, FileCommit, GitPath, InProgress, Integration,
    RebaseAction, RebaseStep, RepoHandle, ResetMode, Sequence,
};

use crate::GitError;
use crate::cli::{run, run_local, run_local_env, run_probe};
use crate::write::{literal, with_paths};

/// Limite di sicurezza per una ricerca nel corpo dei messaggi.
const GREP_TIMEOUT: Duration = Duration::from_secs(600);

/// `git mergetool` apre un programma esterno e aspetta che l'utente lo chiuda.
const MERGETOOL_TIMEOUT: Duration = Duration::from_secs(4 * 3600);
const BLAME_TIMEOUT: Duration = Duration::from_secs(300);

fn dir(repo: &RepoHandle) -> Result<&std::path::Path, GitError> {
    repo.work_dir
        .as_deref()
        .ok_or_else(|| GitError::Command(harmonia_i18n::tr().err_bare_repo().into()))
}

/// Esegue un comando che può fermarsi su conflitti: in caso di uscita non riuscita controlla lo stato.
fn integrate(
    repo: &RepoHandle,
    args: &[&str],
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    integrate_env(repo, args, &[], status)
}

fn integrate_env(
    repo: &RepoHandle,
    args: &[&str],
    env: &[(&str, &str)],
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    match run_local_env(dir(repo)?, args, env) {
        Ok(_) => {
            // Un rebase può terminare "con successo" fermandosi comunque (es. commit vuoto): lo dice lo stato.
            let st = status()?;
            Ok(if st.in_progress.is_some() && st.conflicts() > 0 {
                Integration::Conflicts
            } else {
                Integration::Done
            })
        }
        Err(e) => {
            let st = status()?;
            if st.conflicts() > 0 {
                Ok(Integration::Conflicts)
            } else {
                Err(e)
            }
        }
    }
}

pub(crate) fn merge(
    repo: &RepoHandle,
    target: &str,
    no_ff: bool,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let mut args = vec!["merge", "--no-edit"];
    if no_ff {
        args.push("--no-ff");
    }
    args.push(target);
    integrate(repo, &args, status)
}

pub(crate) fn rebase(
    repo: &RepoHandle,
    onto: &str,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    integrate(repo, &["rebase", onto], status)
}

pub(crate) fn reset(repo: &RepoHandle, target: &str, mode: ResetMode) -> Result<(), GitError> {
    let flag = match mode {
        ResetMode::Soft => "--soft",
        ResetMode::Mixed => "--mixed",
        ResetMode::Hard => "--hard",
        ResetMode::Keep => "--keep",
    };
    run_local(dir(repo)?, &["reset", "-q", flag, target, "--"], None).map(|_| ())
}

/// I comandi del bisect si leggono dal loro output: in inglese, qualunque sia la lingua di git.
const ENGLISH: &[(&str, &str)] = &[("LC_ALL", "C"), ("LANGUAGE", "C")];

pub(crate) fn bisect_start(repo: &RepoHandle, bad: &str, good: &str) -> Result<BisectStep, GitError> {
    let out = run_local_env(dir(repo)?, &["bisect", "start", bad, good, "--"], ENGLISH)?;
    bisect_step(repo, &String::from_utf8_lossy(&out))
}

pub(crate) fn bisect_mark(
    repo: &RepoHandle,
    mark: BisectMark,
    commit: Option<&str>,
) -> Result<BisectStep, GitError> {
    let verb = match mark {
        BisectMark::Good => "good",
        BisectMark::Bad => "bad",
        BisectMark::Skip => "skip",
    };
    let mut args = vec!["bisect", verb];
    args.extend(commit);
    let out = run_local_env(dir(repo)?, &args, ENGLISH)?;
    bisect_step(repo, &String::from_utf8_lossy(&out))
}

/// Interpreta l'esito di `git bisect start|good|bad|skip`. Il commit trovato si ricava dai ref del bisect, che non
/// dipendono dalla versione di git: è trovato quando `refs/bisect/bad` è l'unico commit non raggiungibile da un
/// `refs/bisect/good-*`. Altrimenti `Bisecting: 3 revisions left to test after this (roughly 2 steps)` dà quanti
/// commit restano.
fn bisect_step(repo: &RepoHandle, out: &str) -> Result<BisectStep, GitError> {
    if let Some(id) = bisect_found_from_refs(repo)? {
        return Ok(BisectStep::Found(id));
    }
    let numbers = |line: &str| -> Vec<u32> {
        line.split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    let (remaining, steps) = out
        .lines()
        .find(|l| l.starts_with("Bisecting:"))
        .map(numbers)
        .and_then(|n| Some((*n.first()?, n.get(1).copied().unwrap_or(0))))
        .unwrap_or((0, 0));
    // Il commit in prova è HEAD: più affidabile della riga `[sha] …`.
    let head = run_local(dir(repo)?, &["rev-parse", "HEAD"], None)?;
    let commit = parse_oid(String::from_utf8_lossy(&head).trim())
        .ok_or_else(|| GitError::Command("rev-parse HEAD".into()))?;
    Ok(BisectStep::Testing {
        commit,
        remaining,
        steps,
    })
}

/// Il primo commit cattivo, se il bisect è concluso: `refs/bisect/bad` è l'unico candidato rimasto. `None` se il
/// bisect continua o se i ref mancano (es. bisect non avviato).
fn bisect_found_from_refs(repo: &RepoHandle) -> Result<Option<Oid>, GitError> {
    let args = [
        "rev-list",
        "refs/bisect/bad",
        "--not",
        "--glob=refs/bisect/good-*",
    ];
    let Ok(out) = run_probe(dir(repo)?, &args) else {
        return Ok(None);
    };
    let out = String::from_utf8_lossy(&out);
    let mut candidates = out.lines().map(str::trim).filter(|l| !l.is_empty());
    Ok(match (candidates.next(), candidates.next()) {
        (Some(only), None) => parse_oid(only),
        _ => None,
    })
}

/// Percorso per la `sh` di git (anche su Windows), tra apici singoli.
fn sh_quote(path: &std::path::Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    format!("'{}'", path.replace('\'', r"'\''"))
}

/// Todo di `git rebase -i` per `steps`. I nuovi messaggi (reword, gruppi squash) finiscono in file di `work` e si
/// applicano con un `exec git commit --amend` alla fine del gruppo: nessun editor e nessun testo da quotare.
fn rebase_todo(steps: &[RebaseStep], work: &std::path::Path) -> Result<String, GitError> {
    let io = |e: std::io::Error| GitError::Command(e.to_string());
    let amend = |file: &std::path::Path| {
        format!(
            "exec git commit --amend --only --allow-empty -F {}\n",
            sh_quote(file)
        )
    };
    let mut todo = String::new();
    let mut pending: Option<std::path::PathBuf> = None;
    let mut started = false;
    for (n, step) in steps.iter().enumerate() {
        match &step.action {
            RebaseAction::Pick | RebaseAction::Reword(_) => {
                if let Some(file) = pending.take() {
                    todo.push_str(&amend(&file));
                }
                todo.push_str(&format!("pick {}\n", step.id));
                started = true;
                if let RebaseAction::Reword(message) = &step.action {
                    if message.trim().is_empty() {
                        return Err(GitError::Command(
                            harmonia_i18n::tr().err_rebase_empty_message().into(),
                        ));
                    }
                    let file = work.join(format!("msg-{n}"));
                    std::fs::write(&file, message).map_err(io)?;
                    pending = Some(file);
                }
            }
            RebaseAction::Squash | RebaseAction::Fixup => {
                if !started {
                    return Err(GitError::Command(
                        harmonia_i18n::tr().err_rebase_squash_first().into(),
                    ));
                }
                todo.push_str(&format!("fixup {}\n", step.id));
            }
            RebaseAction::Drop => todo.push_str(&format!("drop {}\n", step.id)),
        }
    }
    if let Some(file) = pending {
        todo.push_str(&amend(&file));
    }
    Ok(todo)
}

/// `base_has_parent`: `false` se `base` è il primo commit del repo (si usa `--root`).
pub(crate) fn rebase_interactive(
    repo: &RepoHandle,
    base: &Oid,
    base_has_parent: bool,
    steps: &[RebaseStep],
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let io = |e: std::io::Error| GitError::Command(e.to_string());
    let work = repo.git_dir.join("harmonia-rebase");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(io)?;
    let todo = work.join("todo");
    std::fs::write(&todo, rebase_todo(steps, &work)?).map_err(io)?;
    let editor = format!("cp {}", sh_quote(&todo));
    let upstream = format!("{base}^");
    let args: &[&str] = if base_has_parent {
        &["rebase", "-i", upstream.as_str()]
    } else {
        &["rebase", "-i", "--root"]
    };
    integrate_env(repo, args, &[("GIT_SEQUENCE_EDITOR", editor.as_str())], status)
}

pub(crate) fn cherry_pick(
    repo: &RepoHandle,
    commit: &Oid,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let sha = commit.to_string();
    integrate(repo, &["cherry-pick", sha.as_str()], status)
}

pub(crate) fn submodule_update(repo: &RepoHandle, paths: &[GitPath]) -> Result<(), GitError> {
    let specs: Vec<String> = paths.iter().map(literal).collect();
    let mut args = vec!["submodule", "update", "--init", "--recursive", "--"];
    args.extend(specs.iter().map(String::as_str));
    run_local(dir(repo)?, &args, None).map(|_| ())
}

pub(crate) fn format_patch(repo: &RepoHandle, commit: &Oid) -> Result<String, GitError> {
    let sha = commit.to_string();
    let out = run_local(
        dir(repo)?,
        &["format-patch", "-1", "--stdout", sha.as_str()],
        None,
    )?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

pub(crate) fn apply_patch_file(
    repo: &RepoHandle,
    path: &std::path::Path,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let io = |e: std::io::Error| GitError::Command(format!("{}: {e}", path.display()));
    let mut head = [0u8; 5];
    let n = std::io::Read::read(&mut std::fs::File::open(path).map_err(io)?, &mut head).map_err(io)?;
    let file = path.to_string_lossy();
    // Le patch di `git format-patch` iniziano con `From <sha> <data>`, come una casella mbox.
    if head[..n] == *b"From " {
        integrate(repo, &["am", "--3way", "--", file.as_ref()], status)
    } else {
        run_local(dir(repo)?, &["apply", "--", file.as_ref()], None).map(|_| Integration::Done)
    }
}

pub(crate) fn revert(
    repo: &RepoHandle,
    commit: &Oid,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let sha = commit.to_string();
    integrate(repo, &["revert", "--no-edit", sha.as_str()], status)
}

pub(crate) fn sequence(
    repo: &RepoHandle,
    op: InProgress,
    action: Sequence,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let command = match op {
        InProgress::Merge => "merge",
        InProgress::Rebase => "rebase",
        InProgress::CherryPick => "cherry-pick",
        InProgress::Revert => "revert",
        InProgress::ApplyMailbox => "am",
        InProgress::Bisect => {
            return match action {
                Sequence::Abort => {
                    run_local(dir(repo)?, &["bisect", "reset"], None).map(|_| Integration::Done)
                }
                _ => Err(GitError::Command(
                    harmonia_i18n::tr().err_bisect_terminal().into(),
                )),
            };
        }
    };
    let flag = match action {
        Sequence::Continue => "--continue",
        Sequence::Abort => "--abort",
        Sequence::Skip => "--skip",
    };
    if action == Sequence::Skip && matches!(op, InProgress::Merge) {
        return Err(GitError::Command(
            harmonia_i18n::tr().err_merge_cannot_skip().into(),
        ));
    }
    integrate(repo, &[command, flag], status)
}

/// Per i file in conflitto: prende la versione "nostra" (branch corrente) o "loro" e la segna come risolta.
pub(crate) fn take_side(repo: &RepoHandle, paths: &[GitPath], ours: bool) -> Result<(), GitError> {
    let side = if ours { "--ours" } else { "--theirs" };
    with_paths(dir(repo)?, &["checkout", side], paths)?;
    with_paths(dir(repo)?, &["add"], paths)
}

/// Apre il merge tool configurato in git (`merge.tool`) sul file e aspetta che venga chiuso.
pub(crate) fn mergetool(repo: &RepoHandle, path: &GitPath, cancel: &Cancel) -> Result<(), GitError> {
    let spec = literal(path);
    run(
        dir(repo)?,
        &["mergetool", "--no-prompt", "--", spec.as_str()],
        MERGETOOL_TIMEOUT,
        cancel,
        &mut |_| {},
    )
    .map(|_| ())
}

pub(crate) fn stash_push(
    repo: &RepoHandle,
    message: Option<&str>,
    paths: &[GitPath],
    include_untracked: bool,
) -> Result<(), GitError> {
    let mut args = vec!["stash", "push"];
    if include_untracked {
        args.push("--include-untracked");
    }
    let message = message.map(str::trim).filter(|m| !m.is_empty());
    if let Some(m) = message {
        args.extend(["-m", m]);
    }
    let dir = dir(repo)?;
    if paths.is_empty() {
        return run_local(dir, &args, None).map(|_| ());
    }
    // `git stash push -- file` conosce solo i file dell'index: rifiuterebbe quelli cancellati in stage, compreso il
    // nome vecchio di una rinomina. Si rimettono nell'index, dove risultano cancellati dalla sola working tree.
    let staged = run_local(
        dir,
        &[
            "diff",
            "--cached",
            "--no-renames",
            "--name-only",
            "--diff-filter=D",
            "-z",
        ],
        None,
    )?;
    let deleted: std::collections::HashSet<&[u8]> = staged.split(|&b| b == 0).collect();
    let missing: Vec<GitPath> = paths
        .iter()
        .filter(|p| deleted.contains(p.as_bytes()))
        .cloned()
        .collect();
    with_paths(dir, &["reset", "-q"], &missing)?;
    with_paths(dir, &args, paths).inspect_err(|_| {
        // Stash rifiutato: l'index torna com'era.
        let _ = with_paths(dir, &["rm", "--cached", "-q"], &missing);
    })
}

pub(crate) fn stash_apply(
    repo: &RepoHandle,
    index: usize,
    pop: bool,
    status: impl Fn() -> Result<harmonia_core::repo::RepoStatus, GitError>,
) -> Result<Integration, GitError> {
    let reference = format!("stash@{{{index}}}");
    let verb = if pop { "pop" } else { "apply" };
    // Con conflitti `git stash pop` non elimina lo stash: nessun rischio di perderlo.
    match run_local(dir(repo)?, &["stash", verb, reference.as_str()], None) {
        Ok(_) => Ok(Integration::Done),
        Err(e) => {
            if status()?.conflicts() > 0 {
                Ok(Integration::Conflicts)
            } else {
                Err(e)
            }
        }
    }
}

pub(crate) fn stash_drop(repo: &RepoHandle, index: usize) -> Result<(), GitError> {
    let reference = format!("stash@{{{index}}}");
    run_local(dir(repo)?, &["stash", "drop", reference.as_str()], None).map(|_| ())
}

fn parse_oid(hex: &str) -> Option<Oid> {
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok()))
        .collect();
    Oid::from_bytes(&bytes?)
}

/// Commit di tutti i ref che hanno modificato `path` (vedi [`crate::GitBackend::commits_touching`]).
pub(crate) fn commits_touching(repo: &RepoHandle, path: &str, cancel: &Cancel) -> Result<Vec<Oid>, GitError> {
    let dir = repo.work_dir.clone().unwrap_or_else(|| repo.git_dir.clone());
    // `:(top)`: il percorso è relativo alla radice del repo; `:(literal)` niente glob, come lo scrive l'utente.
    let spec = format!(":(top,literal){}", path.trim_matches('/'));
    let args = ["log", "--all", "--format=%H", "--", spec.as_str()];
    let out = run(&dir, &args, GREP_TIMEOUT, cancel, &mut |_| {})?;
    Ok(out.lines().filter_map(|l| parse_oid(l.trim())).collect())
}

/// Commit che hanno toccato `path`, dal più recente, seguendo i rename, a partire da HEAD e da `at`.
pub(crate) fn file_history(
    repo: &RepoHandle,
    path: &GitPath,
    at: Option<&Oid>,
    limit: usize,
) -> Result<Vec<FileCommit>, GitError> {
    let max = format!("--max-count={limit}");
    let spec = path.display().into_owned();
    let rev = at.map(ToString::to_string);
    let mut args = vec![
        "-c",
        "core.quotepath=false",
        "log",
        "--follow",
        &max,
        "--name-only",
        "--format=%x01%H%x00%an%x00%ct%x00%s",
        "HEAD",
    ];
    args.extend(rev.as_deref());
    args.extend(["--", spec.as_str()]);
    let out = run_local(dir(repo)?, &args, None)?;
    let text = String::from_utf8_lossy(&out);
    let mut result = Vec::new();
    for record in text.split('\u{1}').filter(|r| !r.trim().is_empty()) {
        let mut lines = record.lines();
        let header = lines.next().unwrap_or_default();
        let mut fields = header.split('\0');
        let (Some(sha), Some(author), Some(time), Some(summary)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let Some(id) = parse_oid(sha) else { continue };
        let file = lines.map(str::trim).find(|l| !l.is_empty()).unwrap_or(&spec);
        result.push(FileCommit {
            commit: CommitSummary {
                id,
                summary: summary.to_owned(),
                author: author.to_owned(),
                time: time.parse().unwrap_or_default(),
            },
            path: GitPath::new(file.as_bytes().to_vec()),
        });
    }
    Ok(result)
}

/// Blame del file nella versione di HEAD (o di `at`), con autore e data per ogni riga.
pub(crate) fn blame(
    repo: &RepoHandle,
    path: &GitPath,
    at: Option<&Oid>,
    cancel: &Cancel,
) -> Result<Vec<BlameLine>, GitError> {
    let spec = path.display().into_owned();
    let rev = at.map(ToString::to_string);
    // Senza revisione git leggerebbe il file su disco: le righe non ancora in un commit avrebbero un SHA di zeri.
    let args = [
        "blame",
        "--line-porcelain",
        rev.as_deref().unwrap_or("HEAD"),
        "--",
        spec.as_str(),
    ];
    let out = run(dir(repo)?, &args, BLAME_TIMEOUT, cancel, &mut |_| {})?;
    let mut lines = Vec::new();
    let (mut commit, mut author, mut time, mut summary) = (None, String::new(), 0i64, String::new());
    for line in out.lines() {
        if let Some(text) = line.strip_prefix('\t') {
            if let Some(id) = commit.take() {
                lines.push(BlameLine {
                    commit: id,
                    author: std::mem::take(&mut author),
                    time,
                    summary: std::mem::take(&mut summary),
                    text: text.to_owned(),
                });
            }
        } else if let Some(v) = line.strip_prefix("author ") {
            v.clone_into(&mut author);
        } else if let Some(v) = line.strip_prefix("committer-time ") {
            time = v.parse().unwrap_or_default();
        } else if let Some(v) = line.strip_prefix("summary ") {
            v.clone_into(&mut summary);
        } else if commit.is_none()
            && let Some(sha) = line.split(' ').next()
            && sha.len() >= 40
            && let Some(id) = parse_oid(sha)
        {
            commit = Some(id);
        }
    }
    Ok(lines)
}

/// Commit (di tutti i ref) il cui messaggio completo contiene tutte le `words`, senza distinzione di maiuscole;
/// con `authors`, solo di un autore che ne contiene uno. Annullabile: il processo git viene chiuso.
pub(crate) fn grep_log(
    repo: &RepoHandle,
    words: &[String],
    authors: &[String],
    limit: usize,
    cancel: &Cancel,
) -> Result<Vec<CommitSummary>, GitError> {
    let max = format!("--max-count={limit}");
    // `--` prima dell'eventuale testo che inizia con `-` non serve: `--grep=` lo racchiude.
    let patterns: Vec<String> = words
        .iter()
        .map(|w| format!("--grep={w}"))
        .chain(authors.iter().map(|a| format!("--author={a}")))
        .collect();
    let dir = repo.work_dir.clone().unwrap_or_else(|| repo.git_dir.clone());
    let mut args = vec!["log", "--all", "-i", "-F", "--all-match"];
    args.extend(patterns.iter().map(String::as_str));
    args.extend([max.as_str(), "--format=%H%x00%an%x00%ct%x00%s"]);
    let out = run(&dir, &args, GREP_TIMEOUT, cancel, &mut |_| {})?;
    Ok(out
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\0');
            let (sha, author, time, summary) = (f.next()?, f.next()?, f.next()?, f.next()?);
            Some(CommitSummary {
                id: parse_oid(sha)?,
                summary: summary.to_owned(),
                author: author.to_owned(),
                time: time.parse().unwrap_or_default(),
            })
        })
        .collect())
}
