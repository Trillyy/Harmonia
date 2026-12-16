//! Comandi personalizzati eseguiti in un repo (`cargo build`, `mvn test`, `npm ci`…), con output raccolto.
//!
//! Il comando passa dalla shell del sistema (`cmd /C` su Windows, `sh -c` altrove) con la cartella del repo come
//! cartella di lavoro e le variabili d'ambiente risolte da [`crate::tools::resolve_env`]. Output (stdout e stderr
//! insieme) limitato alle ultime [`MAX_OUTPUT`] byte e leggibile mentre il comando gira ([`Output`]); annullabile,
//! terminando anche i processi avviati dal comando; su Windows senza finestra di console.
//!
//! In testa all'output, fuori dal limite, c'è la traccia di cosa si esegue ([`trace`]): le variabili impostate da
//! Harmonia con il loro valore, poi la riga del comando.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use harmonia_core::repo::Cancel;
use harmonia_core::sync;
use harmonia_i18n::tr;

/// Output conservato per esecuzione (la coda: di solito contiene l'esito).
pub const MAX_OUTPUT: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(50);
/// Attesa dell'output rimasto dopo l'uscita della shell. Un processo lasciato in background (`start /b`, `&`, il
/// demone di Gradle) eredita stdout e stderr e li tiene aperti: aspettarlo bloccherebbe il comando, e il suo
/// annullamento, finché vive.
const DRAIN: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    /// `None` se terminato da un segnale.
    pub exit_code: Option<i32>,
    /// Testo di [`Output::text`]: traccia, eventuale avviso di troncamento, output.
    pub output: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    Spawn(String),
    Cancelled,
    Timeout(u64),
}

/// Cosa eseguire e dove.
#[derive(Debug, Clone, Copy)]
pub struct Spec<'a> {
    pub command: &'a str,
    pub dir: &'a Path,
    /// Variabili aggiunte (o sostituite) all'ambiente di Harmonia.
    pub env: &'a [(String, String)],
    /// Chiede ai programmi l'output colorato anche se non scrivono in un terminale ([`COLOR_ENV`]).
    pub force_color: bool,
}

/// Variabili che chiedono l'output colorato ai programmi che le conoscono (Node e molti strumenti, `cargo`). Non
/// compaiono nella traccia e quelle di [`Spec::env`] con lo stesso nome le sostituiscono. Per Maven si aggiungono
/// opzioni a `MAVEN_OPTS` ([`maven_opts`]).
pub const COLOR_ENV: [(&str, &str); 3] = [
    ("FORCE_COLOR", "1"),
    ("CLICOLOR_FORCE", "1"),
    ("CARGO_TERM_COLOR", "always"),
];

/// Opzioni che chiedono a Maven l'output colorato: `style.color` lo accende anche senza terminale,
/// `jansi.passthrough` impedisce alla libreria della console di toglierlo (su Windows, scrivendo in una pipe).
const MAVEN_COLOR: &str = "-Dstyle.color=always -Djansi.passthrough=true";

/// `MAVEN_OPTS` con le opzioni del colore aggiunte a quelle esistenti (da `env`, se no da `base`), così vale per
/// ogni Maven lanciato dal comando, anche da `mvnw` o da uno script. `None` se `style.color` è già impostato: la
/// scelta dell'utente resta.
fn maven_opts(env: &[(String, String)], base: impl Fn(&str) -> Option<String>) -> Option<String> {
    let current = env
        .iter()
        .rev()
        .find(|(name, _)| crate::tools::same_var(name, "MAVEN_OPTS"))
        .map(|(_, value)| value.clone())
        .or_else(|| base("MAVEN_OPTS"))
        .unwrap_or_default();
    if current.contains("style.color") {
        return None;
    }
    Some(format!("{} {MAVEN_COLOR}", current.trim()).trim().to_owned())
}

#[cfg(windows)]
fn no_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}

fn shell(command: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/D", "/S", "/C", command]);
        #[cfg(windows)]
        no_window(&mut c);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        // Un gruppo di processi proprio: annullando si termina il gruppo intero, non solo `sh`.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        c
    }
}

/// Termina il processo e quelli che ha avviato (`mvn` → `java`), poi lo attende.
fn kill_tree(child: &mut Child) {
    let pid = child.id().to_string();
    let mut killer = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &pid]);
        #[cfg(windows)]
        no_window(&mut c);
        c
    } else {
        let mut c = Command::new("kill");
        c.args(["-KILL", "--", &format!("-{pid}")]);
        c
    };
    let killed = killer
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !killed {
        // Ripiego: almeno la shell.
        let _ = child.kill();
    }
    let _ = child.wait();
}

#[derive(Default)]
struct Tail {
    /// Traccia del comando ([`trace`]): non conta nel limite e non si scarta.
    header: String,
    data: Vec<u8>,
    truncated: bool,
    /// Cresce a ogni blocco ricevuto: chi mostra l'output rilegge il testo solo quando cambia.
    generation: u64,
}

struct Shared {
    tail: Mutex<Tail>,
    on_change: Box<dyn Fn() + Send + Sync>,
}

/// Coda limitata dell'output di un comando, scritta dai lettori di stdout e stderr e leggibile mentre il comando
/// gira. Le copie condividono lo stesso contenuto.
#[derive(Clone)]
pub struct Output(Arc<Shared>);

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Output")
            .field("generation", &self.generation())
            .finish_non_exhaustive()
    }
}

impl Default for Output {
    fn default() -> Self {
        Self::new(|| {})
    }
}

impl Output {
    /// Output vuoto; `on_change` è chiamata (dal thread di lettura) a ogni blocco ricevuto, per ridisegnare.
    pub fn new(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            tail: Mutex::new(Tail::default()),
            on_change: Box::new(on_change),
        }))
    }

    fn push(&self, bytes: &[u8]) {
        {
            let mut tail = sync::lock(&self.0.tail);
            tail.data.extend_from_slice(bytes);
            if tail.data.len() > MAX_OUTPUT {
                // Si scarta fino alla fine della riga tagliata: niente mezzi caratteri né mezze sequenze ANSI.
                let excess = tail.data.len() - MAX_OUTPUT;
                let cut = tail.data[excess..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(excess, |i| excess + i + 1);
                tail.data.drain(..cut);
                tail.truncated = true;
            }
            tail.generation += 1;
        }
        (self.0.on_change)();
    }

    fn set_header(&self, header: String) {
        {
            let mut tail = sync::lock(&self.0.tail);
            tail.header = header;
            tail.generation += 1;
        }
        (self.0.on_change)();
    }

    /// Numero di blocchi ricevuti finora: se non cambia, il testo è lo stesso.
    pub fn generation(&self) -> u64 {
        sync::lock(&self.0.tail).generation
    }

    /// Testo da mostrare: la traccia del comando, l'avviso se l'inizio dell'output è stato scartato, poi l'output
    /// ricevuto finora (UTF-8 non valido sostituito).
    pub fn text(&self) -> String {
        let tail = sync::lock(&self.0.tail);
        let mut out = tail.header.clone();
        if tail.truncated {
            out.push_str(tr().out_output_truncated());
            out.push('\n');
        }
        out.push_str(&String::from_utf8_lossy(&tail.data));
        out
    }

    /// Righe in testa a [`Self::text`] che non vengono dal comando (traccia e avviso di output troncato), da
    /// mostrare in modo diverso.
    pub fn header_lines(&self) -> usize {
        let tail = sync::lock(&self.0.tail);
        tail.header.lines().count() + usize::from(tail.truncated)
    }
}

fn reader(mut source: impl Read + Send + 'static, output: Output) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = source.read(&mut buf) {
            if n == 0 {
                break;
            }
            output.push(&buf[..n]);
        }
    })
}

/// Traccia di `spec` da mostrare prima dell'output: una riga `NOME=valore` per ogni variabile impostata da
/// Harmonia (non tutto l'ambiente), poi `> comando`.
pub fn trace(spec: &Spec<'_>) -> String {
    let mut out = String::new();
    for (name, value) in spec.env {
        out.push_str(&format!("{name}={value}\n"));
    }
    out.push_str(&format!("> {}\n", spec.command));
    out
}

/// Esegue il comando di `spec` scrivendo l'output in `output`, preceduto dalla sua traccia ([`trace`]). Termina il comando e i processi che ha avviato se
/// `cancel` scatta o dopo `timeout` (`None`: nessun limite, solo l'annullamento).
pub fn run(
    spec: &Spec<'_>,
    timeout: Option<Duration>,
    cancel: &Cancel,
    output: &Output,
) -> Result<CommandResult, CommandError> {
    output.set_header(trace(spec));
    let mut shell = shell(spec.command);
    if spec.force_color {
        shell.envs(COLOR_ENV);
    }
    shell.envs(spec.env.iter().map(|(k, v)| (k, v)));
    if spec.force_color
        && let Some(opts) = maven_opts(spec.env, |name| std::env::var(name).ok())
    {
        // Dopo le variabili dell'utente: le completa invece di esserne sostituito.
        shell.env("MAVEN_OPTS", opts);
    }
    let mut child = shell
        .current_dir(spec.dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| CommandError::Spawn(e.to_string()))?;
    let readers: Vec<std::thread::JoinHandle<()>> = [
        child.stdout.take().map(|s| reader(s, output.clone())),
        child.stderr.take().map(|s| reader(s, output.clone())),
    ]
    .into_iter()
    .flatten()
    .collect();

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                kill_tree(&mut child);
                return Err(CommandError::Spawn(e.to_string()));
            }
        }
        let expired = timeout.is_some_and(|t| started.elapsed() > t);
        if cancel.is_cancelled() || expired {
            kill_tree(&mut child);
            return Err(if cancel.is_cancelled() {
                CommandError::Cancelled
            } else {
                CommandError::Timeout(timeout.map_or(0, |t| t.as_secs()))
            });
        }
        std::thread::sleep(POLL);
    };
    let drained = Instant::now() + DRAIN;
    while readers.iter().any(|r| !r.is_finished()) && Instant::now() < drained {
        std::thread::sleep(Duration::from_millis(10));
    }
    // I lettori ancora attivi restano staccati: aggiungono all'output quello che il processo in background scrive
    // e finiscono quando chiude i canali.
    Ok(CommandResult {
        exit_code: status.code(),
        output: output.text(),
        truncated: sync::lock(&output.0.tail).truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::{MAVEN_COLOR, MAX_OUTPUT, Output, maven_opts};

    #[test]
    fn truncation_drops_whole_lines() {
        let output = Output::default();
        let line = "\u{1b}[32mriga di output\u{1b}[0m\n";
        for _ in 0..(MAX_OUTPUT / line.len() + 10) {
            output.push(line.as_bytes());
        }
        let text = output.text();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some(harmonia_i18n::tr().out_output_truncated()));
        assert!(
            lines.all(|l| l == line.trim_end()),
            "nessuna riga tagliata a metà"
        );
    }

    fn var(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn maven_color_is_added_to_existing_options() {
        assert_eq!(maven_opts(&[], |_| None).as_deref(), Some(MAVEN_COLOR));
        let system = |_: &str| Some("-Xmx1g".to_owned());
        assert_eq!(maven_opts(&[], system), Some(format!("-Xmx1g {MAVEN_COLOR}")));
        // Le variabili di Harmonia vincono su quelle del sistema.
        let env = [var("MAVEN_OPTS", "-Xmx2g")];
        assert_eq!(maven_opts(&env, system), Some(format!("-Xmx2g {MAVEN_COLOR}")));
    }

    #[test]
    fn a_style_color_chosen_by_the_user_is_kept() {
        let env = [var("MAVEN_OPTS", "-Dstyle.color=never")];
        assert_eq!(maven_opts(&env, |_| None), None);
    }
}
