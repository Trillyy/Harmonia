//! Operazioni eseguite con la CLI `git` (rete, e in futuro hook e firme): rispettano al 100% la configurazione
//! dell'utente (SSH agent, credential manager, proxy). PLAN.md §3.
//!
//! - `GIT_TERMINAL_PROMPT=0`: un job non deve mai restare appeso in attesa di una password sul terminale
//!   (i credential manager grafici continuano a funzionare).
//! - Su Windows il processo parte senza finestra di console.
//! - Annullamento e timeout terminano il processo `git`.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use harmonia_core::repo::{Cancel, Progress};

use crate::GitError;

/// Ultime righe di stderr riportate in caso di errore.
const ERROR_TAIL_LINES: usize = 6;
const POLL: Duration = Duration::from_millis(50);

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        // Nessun editor interattivo: `--continue` di merge/rebase/cherry-pick accetta il messaggio proposto.
        .env("GIT_EDITOR", "true")
        .env("GIT_SEQUENCE_EDITOR", "true")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Interpreta una riga di progresso di git (`Receiving objects:  45% (450/1000)`).
fn parse_progress(line: &str) -> Progress {
    let percent = line
        .split_whitespace()
        .find_map(|w| w.strip_suffix('%')?.parse::<u8>().ok());
    Progress {
        message: line.trim().to_owned(),
        percent,
    }
}

/// Timeout dei comandi locali (commit con hook lenti, checkout di working tree grandi).
const LOCAL_TIMEOUT: Duration = Duration::from_secs(600);

/// Esegue `git args` in `dir`, inoltrando le righe di stderr come progresso. Restituisce stdout.
pub(crate) fn run(
    dir: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<String, GitError> {
    run_raw(dir, args, None, &[], timeout, cancel, progress)
        .map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Comando locale breve (stage, commit, checkout…): nessun progresso, non annullabile.
pub(crate) fn run_local(dir: &Path, args: &[&str], stdin: Option<Vec<u8>>) -> Result<Vec<u8>, GitError> {
    run_raw(
        dir,
        args,
        stdin,
        &[],
        LOCAL_TIMEOUT,
        &Cancel::default(),
        &mut |_| {},
    )
}

/// Come [`run_local`], con variabili d'ambiente in più (o che sostituiscono quelle di [`command`]).
pub(crate) fn run_local_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>, GitError> {
    run_raw(
        dir,
        args,
        None,
        env,
        LOCAL_TIMEOUT,
        &Cancel::default(),
        &mut |_| {},
    )
}

/// Riconosce gli errori di autenticazione (messaggi di git in inglese o tradotti, SSH, HTTPS).
fn is_auth_error(message: &str) -> bool {
    const PATTERNS: &[&str] = &[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "host key verification failed",
        "invalid username or password",
        "403",
        "autenticazione non riuscita",
    ];
    let lower = message.to_lowercase();
    PATTERNS.iter().any(|p| lower.contains(p))
}

fn run_raw(
    dir: &Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    env: &[(&str, &str)],
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<Vec<u8>, GitError> {
    let mut cmd = command(dir);
    cmd.args(args)
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| GitError::GitNotFound(e.to_string()))?;
    if let (Some(data), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // Su un thread: con input grandi la scrittura si bloccherebbe finché git non legge.
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(&data);
        });
    }

    // stderr letto su un thread: git separa gli aggiornamenti di progresso con `\r`.
    let (tx, rx) = mpsc::channel::<String>();
    let stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let Some(mut stderr) = stderr else { return };
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    if !line.is_empty() {
                        let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                        line.clear();
                    }
                } else {
                    line.push(b);
                }
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    });
    let mut stdout = child.stdout.take();
    let stdout_reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.read_to_end(&mut out);
        }
        out
    });

    let started = Instant::now();
    let mut lines: Vec<String> = Vec::new();
    let status = loop {
        for line in rx.try_iter() {
            progress(parse_progress(&line));
            lines.push(line);
        }
        if let Some(status) = child.try_wait().map_err(|e| GitError::Command(e.to_string()))? {
            break status;
        }
        if cancel.is_cancelled() || started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancel.is_cancelled() {
                GitError::Cancelled
            } else {
                GitError::Timeout(timeout.as_secs())
            });
        }
        std::thread::sleep(POLL);
    };
    let _ = reader.join();
    lines.extend(rx.try_iter());
    let stdout = stdout_reader.join().unwrap_or_default();

    if status.success() {
        return Ok(stdout);
    }
    // Le righe di progresso non aiutano a capire l'errore: si tengono le ultime righe "vere".
    let tail: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| !l.contains('%'))
        .rev()
        .take(ERROR_TAIL_LINES)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let message = if tail.is_empty() {
        harmonia_i18n::tr().err_git_exit(&args.join(" "), status)
    } else {
        tail.join("\n")
    };
    if is_auth_error(&message) {
        return Err(GitError::Auth(message));
    }
    Err(GitError::Command(message))
}

#[cfg(test)]
mod tests {
    use super::{is_auth_error, parse_progress};

    #[test]
    fn auth_errors_are_recognized() {
        for msg in [
            "fatal: Authentication failed for 'https://github.com/acme/x.git/'",
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "git@github.com: Permission denied (publickey).",
            "Host key verification failed.",
            "remote: Invalid username or password.",
        ] {
            assert!(is_auth_error(msg), "{msg}");
        }
        assert!(!is_auth_error(
            "fatal: unable to access 'https://x/': Could not resolve host: x"
        ));
        assert!(!is_auth_error("! [rejected]        main -> main (fetch first)"));
    }

    #[test]
    fn progress_percentages() {
        assert_eq!(
            parse_progress("Receiving objects:  45% (450/1000)").percent,
            Some(45)
        );
        assert_eq!(parse_progress("From github.com:acme/x").percent, None);
    }
}
