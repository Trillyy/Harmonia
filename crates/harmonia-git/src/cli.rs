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

use crate::{GitError, Net};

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

/// Righe di stderr da riportare in caso di errore. Le righe di progresso e quelle vuote non aiutano a capire
/// l'errore. Si tengono le ultime [`ERROR_TAIL_LINES`] righe, ma se la prima riga `fatal:`/`error:` cade prima di
/// quella finestra si parte da lei: i messaggi lunghi di git (es. upstream con nome diverso) finiscono con
/// consigli generici ("see … in 'git help config'") che, da soli, non dicono cosa è andato storto.
fn error_tail(lines: &[String]) -> Vec<&str> {
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| l.trim_end())
        .filter(|l| !l.is_empty() && !l.contains('%'))
        .collect();
    let last_window = lines.len().saturating_sub(ERROR_TAIL_LINES);
    let start = lines
        .iter()
        .position(|l| l.starts_with("fatal:") || l.starts_with("error:"))
        .map_or(last_window, |i| i.min(last_window));
    lines.into_iter().skip(start).take(ERROR_TAIL_LINES).collect()
}

/// Timeout dei comandi locali (commit con hook lenti, checkout di working tree grandi).
const LOCAL_TIMEOUT: Duration = Duration::from_secs(600);

/// Esegue `git args` in `dir`, inoltrando le righe di stderr come progresso. Restituisce stdout.
pub(crate) fn run(dir: &Path, args: &[&str], net: &mut Net<'_>) -> Result<String, GitError> {
    run_raw(dir, args, Extra::default(), net).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Comando locale breve (stage, commit, checkout…): nessun progresso, non annullabile.
pub(crate) fn run_local(dir: &Path, args: &[&str], stdin: Option<Vec<u8>>) -> Result<Vec<u8>, GitError> {
    let extra = Extra {
        stdin,
        ..Extra::default()
    };
    run_quiet(dir, args, extra)
}

/// Come [`run_local`] senza input, per i comandi di cui conta solo se riescono.
pub(crate) fn run_ok(dir: &Path, args: &[&str]) -> Result<(), GitError> {
    run_local(dir, args, None).map(|_| ())
}

/// Come [`run_local`] senza input, con lo stdout come testo.
pub(crate) fn run_text(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    run_local(dir, args, None).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Come [`run_local`], con variabili d'ambiente in più (o che sostituiscono quelle di [`command`]).
pub(crate) fn run_local_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>, GitError> {
    let extra = Extra {
        env,
        ..Extra::default()
    };
    run_quiet(dir, args, extra)
}

/// Come [`run_local`], per un comando che può fallire per scelta (una sonda, un aggiornamento opportunistico):
/// il fallimento finisce nel log solo a livello debug.
pub(crate) fn run_probe(dir: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    let extra = Extra {
        probe: true,
        ..Extra::default()
    };
    run_quiet(dir, args, extra)
}

/// [`run_raw`] per i comandi locali: nessun progresso, non annullabile.
fn run_quiet(dir: &Path, args: &[&str], extra: Extra<'_>) -> Result<Vec<u8>, GitError> {
    let cancel = Cancel::default();
    let mut progress = |_| {};
    run_raw(
        dir,
        args,
        extra,
        &mut Net::new(LOCAL_TIMEOUT, &cancel, &mut progress),
    )
}

/// Opzioni meno comuni di [`run_raw`].
#[derive(Default)]
struct Extra<'a> {
    stdin: Option<Vec<u8>>,
    env: &'a [(&'a str, &'a str)],
    /// Un fallimento è previsto: niente warning nel log.
    probe: bool,
}

/// Sottocomando da mettere nei log (`fetch`, `commit`…): solo quello, perché gli altri argomenti possono contenere
/// URL con credenziali, messaggi o percorsi. Salta le opzioni globali (`-c chiave=valore`, `--no-pager`…).
fn subcommand<'a>(args: &[&'a str]) -> &'a str {
    let mut it = args.iter();
    while let Some(&a) = it.next() {
        if a == "-c" || a == "-C" {
            it.next();
        } else if !a.starts_with('-') {
            return a;
        }
    }
    "?"
}

/// Maschera le credenziali negli URL (`https://utente:token@host` → `https://***@host`) prima di scriverle nel log.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '\'' | '"'))
            .unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(at) => {
                out.push_str("***");
                rest = &tail[at..];
            }
            None => rest = tail,
        }
    }
    out.push_str(rest);
    out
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
        // Non "403" da solo: comparirebbe anche in SHA, nomi di file e numeri di riga.
        "error: 403",
        "http 403",
        "autenticazione non riuscita",
    ];
    let lower = message.to_lowercase();
    PATTERNS.iter().any(|p| lower.contains(p))
}

fn run_raw(dir: &Path, args: &[&str], extra: Extra<'_>, net: &mut Net<'_>) -> Result<Vec<u8>, GitError> {
    let Extra { stdin, env, probe } = extra;
    let (timeout, cancel) = (net.timeout, net.cancel);
    let mut cmd = command(dir);
    cmd.args(args)
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let sub = subcommand(args);
    let mut child = cmd.spawn().map_err(|error| {
        tracing::error!(%error, cmd = sub, "impossibile avviare git");
        // Anche una cartella sparita dà `NotFound`; gli altri errori (es. riga di comando troppo lunga) non c'entrano
        // con l'installazione di git.
        if error.kind() == std::io::ErrorKind::NotFound && dir.is_dir() {
            GitError::GitNotFound(error.to_string())
        } else {
            GitError::Command(format!("git {sub}: {error}"))
        }
    })?;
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
            (net.progress)(parse_progress(&line));
            lines.push(line);
        }
        if let Some(status) = child.try_wait().map_err(GitError::command)? {
            break status;
        }
        if cancel.is_cancelled() || started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            let elapsed = started.elapsed();
            return Err(if cancel.is_cancelled() {
                tracing::info!(cmd = sub, repo = %dir.display(), ?elapsed, "comando git annullato");
                GitError::Cancelled
            } else {
                tracing::warn!(cmd = sub, repo = %dir.display(), ?elapsed, "timeout del comando git");
                if !probe {
                    lines.extend(rx.try_iter());
                    let message = GitError::Timeout(timeout.as_secs()).to_string();
                    crate::failures::record(args, &message, &lines, b"");
                }
                GitError::Timeout(timeout.as_secs())
            });
        }
        std::thread::sleep(POLL);
    };
    let _ = reader.join();
    lines.extend(rx.try_iter());
    let stdout = stdout_reader.join().unwrap_or_default();

    let elapsed = started.elapsed();
    if status.success() {
        tracing::debug!(cmd = sub, repo = %dir.display(), ?elapsed, "comando git");
        return Ok(stdout);
    }
    let tail = error_tail(&lines);
    let message = if tail.is_empty() {
        harmonia_i18n::tr().err_git_exit(&args.join(" "), status)
    } else {
        tail.join("\n")
    };
    let (code, stderr) = (status.code(), redact(&message));
    if probe {
        tracing::debug!(cmd = sub, repo = %dir.display(), ?code, ?elapsed, %stderr, "comando git fallito (previsto)");
    } else {
        tracing::warn!(cmd = sub, repo = %dir.display(), ?code, ?elapsed, %stderr, "comando git fallito");
        crate::failures::record(args, &message, &lines, &stdout);
    }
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
            "fatal: unable to access 'https://x/': The requested URL returned error: 403",
        ] {
            assert!(is_auth_error(msg), "{msg}");
        }
        assert!(!is_auth_error(
            "fatal: unable to access 'https://x/': Could not resolve host: x"
        ));
        assert!(!is_auth_error("! [rejected]        main -> main (fetch first)"));
        assert!(!is_auth_error("error: could not apply 9a403bc... Fix"));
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
