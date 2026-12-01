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

/// Esegue `git args` in `dir`, inoltrando le righe di stderr come progresso. Restituisce stdout.
pub(crate) fn run(
    dir: &Path,
    args: &[&str],
    timeout: Duration,
    cancel: &Cancel,
    progress: &mut dyn FnMut(Progress),
) -> Result<String, GitError> {
    let mut child = command(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| GitError::GitNotFound(e.to_string()))?;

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
        return Ok(String::from_utf8_lossy(&stdout).into_owned());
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
        format!("git {} terminato con {status}", args.join(" "))
    } else {
        tail.join("\n")
    };
    Err(GitError::Command(message))
}
