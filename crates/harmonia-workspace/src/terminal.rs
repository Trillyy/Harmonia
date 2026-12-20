//! Apertura di un terminale esterno in una cartella, con le variabili d'ambiente di Harmonia.
//!
//! A differenza di [`crate::command`] il processo è indipendente: Harmonia non ne legge l'output e non lo termina.

use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use harmonia_i18n::tr;

/// Per quanto si controlla se il terminale è uscito con un errore (comando sbagliato, programma che manca).
const STARTUP: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);

/// Apre un terminale in `dir` con le variabili `env` in più. `custom` è il comando scelto dall'utente, eseguito dalla
/// shell con `dir` come cartella di lavoro; vuoto o `None`: il terminale del sistema. Cerca programmi sul disco e
/// aspetta fino a due secondi per accorgersi di un errore: da chiamare in background.
pub fn open(dir: &Path, env: &[(String, String)], custom: Option<&str>) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(tr().open_missing().to_owned());
    }
    let custom = custom.map(str::trim).filter(|c| !c.is_empty());
    let mut command = platform::command(dir, env, custom)?;
    let child = command
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    check_startup(child)
}

/// Errore se il processo esce con un codice diverso da zero entro [`STARTUP`]; se è ancora vivo va tutto bene.
fn check_startup(mut child: Child) -> Result<(), String> {
    let started = Instant::now();
    while started.elapsed() < STARTUP {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(tr().terminal_failed(status)),
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// Percorso di `program` in una cartella di `PATH`.
#[cfg(not(target_os = "macos"))]
fn find(program: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        // Non `is_file`: gli alias del Microsoft Store (`WindowsApps\pwsh.exe`) non si possono seguire.
        .find(|p| p.symlink_metadata().is_ok_and(|m| !m.is_dir()))
}

#[cfg(windows)]
mod platform {
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Con `start` la shell ha una console propria, aperta nel terminale predefinito di Windows, e tiene cartella e
    /// variabili: `wt.exe` le perderebbe se Windows Terminal è già aperto. Avviandola direttamente erediterebbe
    /// invece la console da cui è partita Harmonia, se c'è. Se il programma non esiste è `start` stesso a dirlo, con una
    /// finestra di Windows.
    pub fn command(dir: &Path, _env: &[(String, String)], custom: Option<&str>) -> Result<Command, String> {
        let program = custom.map_or_else(default_shell, str::to_owned);
        let mut command = Command::new("cmd");
        // Testo grezzo: l'escaping normale degli argomenti (`\"`) non è quello di cmd. Un percorso non può contenere
        // virgolette. La cartella si passa a `start` perché cmd non accetta un percorso di rete come propria.
        command
            .args(["/D", "/S", "/C"])
            .raw_arg(format!("\"start \"\" /D \"{}\" {program}\"", dir.display()))
            .creation_flags(CREATE_NO_WINDOW);
        Ok(command)
    }

    fn default_shell() -> String {
        ["pwsh.exe", "powershell.exe"]
            .into_iter()
            .find_map(super::find)
            .map_or_else(|| "cmd.exe".to_owned(), |p| format!("\"{}\"", p.display()))
    }
}

#[cfg(unix)]
mod platform {
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::Command;

    pub fn command(dir: &Path, env: &[(String, String)], custom: Option<&str>) -> Result<Command, String> {
        let mut command = match custom {
            Some(line) => {
                let mut c = Command::new("sh");
                c.args(["-c", line]);
                c
            }
            None => system(dir, env)?,
        };
        // Un gruppo di processi proprio: Ctrl+C nel terminale da cui è partita Harmonia non deve chiudere questo.
        command.current_dir(dir).process_group(0);
        Ok(command)
    }

    #[cfg(not(target_os = "macos"))]
    fn system(_dir: &Path, _env: &[(String, String)]) -> Result<Command, String> {
        let chosen = std::env::var("TERMINAL").ok().filter(|t| !t.trim().is_empty());
        chosen
            .as_deref()
            .into_iter()
            .chain([
                "x-terminal-emulator",
                "gnome-terminal",
                "konsole",
                "xfce4-terminal",
                "kitty",
                "alacritty",
                "xterm",
            ])
            .find_map(super::find)
            .map(Command::new)
            .ok_or_else(|| harmonia_i18n::tr().terminal_not_found().to_owned())
    }

    /// `open` non passa le variabili a Terminal: se ce ne sono si apre uno script che le imposta.
    #[cfg(target_os = "macos")]
    fn system(dir: &Path, env: &[(String, String)]) -> Result<Command, String> {
        let mut command = Command::new("open");
        command.args(["-a", "Terminal"]);
        if env.is_empty() {
            command.arg(dir);
        } else {
            command.arg(script(dir, env).map_err(|e| e.to_string())?);
        }
        Ok(command)
    }

    /// Script temporaneo che apre la shell in `dir` con le variabili `env`. Leggibile solo dall'utente, perché i
    /// valori possono essere segreti, e si cancella appena parte.
    #[cfg(target_os = "macos")]
    fn script(dir: &Path, env: &[(String, String)]) -> std::io::Result<std::path::PathBuf> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let quote = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!("harmonia-{}-{nanos}.command", std::process::id()));
        let mut text = format!(
            "#!/bin/sh\nrm -f -- \"$0\"\ncd -- {} || exit 1\n",
            quote(&dir.to_string_lossy())
        );
        for (name, value) in env {
            text.push_str(&format!("export {name}={}\n", quote(value)));
        }
        text.push_str("exec \"${SHELL:-/bin/zsh}\" -l\n");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&path)?;
        file.write_all(text.as_bytes())?;
        Ok(path)
    }
}
