//! Comandi personalizzati eseguiti in ogni repo (`cargo build`, `mvn test`, `npm ci`…), con output raccolto.
//!
//! Il comando passa dalla shell del sistema (`cmd /C` su Windows, `sh -c` altrove) con la cartella del repo come
//! cartella di lavoro. Output (stdout e stderr insieme) limitato alle ultime [`MAX_OUTPUT`] byte; annullabile;
//! su Windows senza finestra di console.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harmonia_core::repo::Cancel;

/// Output conservato per repo (la coda: di solito contiene l'esito).
pub const MAX_OUTPUT: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    /// `None` se terminato da un segnale.
    pub exit_code: Option<i32>,
    pub output: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    Spawn(String),
    Cancelled,
    Timeout(u64),
}

fn shell(command: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/D", "/S", "/C", command]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    }
}

/// Coda limitata dell'output, condivisa tra i lettori di stdout e stderr.
#[derive(Default)]
struct Tail {
    data: Vec<u8>,
    truncated: bool,
}

impl Tail {
    fn push(&mut self, bytes: &[u8]) {
        self.data.extend_from_slice(bytes);
        if self.data.len() > MAX_OUTPUT {
            let excess = self.data.len() - MAX_OUTPUT;
            self.data.drain(..excess);
            self.truncated = true;
        }
    }
}

fn reader(mut source: impl Read + Send + 'static, tail: Arc<Mutex<Tail>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = source.read(&mut buf) {
            if n == 0 {
                break;
            }
            tail.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(&buf[..n]);
        }
    })
}

/// Esegue `command` in `dir`. Termina il processo se `cancel` scatta o dopo `timeout`.
pub fn run(
    command: &str,
    dir: &Path,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<CommandResult, CommandError> {
    let mut child = shell(command)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| CommandError::Spawn(e.to_string()))?;
    let tail = Arc::new(Mutex::new(Tail::default()));
    let readers: Vec<_> = [
        child.stdout.take().map(|s| reader(s, Arc::clone(&tail))),
        child.stderr.take().map(|s| reader(s, Arc::clone(&tail))),
    ]
    .into_iter()
    .flatten()
    .collect();

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| CommandError::Spawn(e.to_string()))? {
            break status;
        }
        if cancel.is_cancelled() || started.elapsed() > timeout {
            // Nota: su Windows `kill` termina `cmd`, non sempre i processi che ha avviato.
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancel.is_cancelled() {
                CommandError::Cancelled
            } else {
                CommandError::Timeout(timeout.as_secs())
            });
        }
        std::thread::sleep(POLL);
    };
    for r in readers {
        let _ = r.join();
    }
    let tail = std::mem::take(&mut *tail.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    Ok(CommandResult {
        exit_code: status.code(),
        output: String::from_utf8_lossy(&tail.data).into_owned(),
        truncated: tail.truncated,
    })
}
