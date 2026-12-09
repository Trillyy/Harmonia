//! Errore completo dei comandi `git` falliti, da leggere a richiesta nella UI: il messaggio d'errore ne riporta solo
//! le righe essenziali.
//!
//! [`capture`] raccoglie i fallimenti dei comandi eseguiti dentro una chiusura sullo stesso thread: così
//! un'operazione su un repo ha l'errore completo dei suoi comandi, anche con altre operazioni in parallelo.
//! Fuori da [`capture`] non si registra nulla, e sui comandi riusciti non costa nulla.

use std::cell::RefCell;
use std::sync::Arc;

/// Byte di output tenuti per comando: oltre, si tiene la parte finale (dove sta l'errore).
const MAX_OUTPUT: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct CommandFailure {
    /// Riga di comando (`git push --progress -- origin HEAD:refs/heads/x`), senza credenziali negli URL.
    pub command: String,
    /// Il messaggio d'errore prodotto (testo di `GitError`): riconosce, tra gli errori mostrati, quelli che vengono
    /// da questo comando (vedi [`behind`]).
    pub message: String,
    /// stderr completo (gli aggiornamenti di progresso ridotti all'ultimo), poi lo stdout se presente.
    pub output: String,
}

thread_local! {
    static CAPTURE: RefCell<Option<Vec<Arc<CommandFailure>>>> = const { RefCell::new(None) };
}

/// Esegue `f` e restituisce, insieme al risultato, i comandi falliti durante la sua esecuzione su questo thread.
pub fn capture<R>(f: impl FnOnce() -> R) -> (R, Vec<Arc<CommandFailure>>) {
    // Chiude la raccolta anche se `f` va in panico: i thread del runner vengono riusati, e una raccolta rimasta
    // aperta prenderebbe i fallimenti delle operazioni successive.
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            let _ = CAPTURE.try_with(|c| c.borrow_mut().take());
        }
    }
    CAPTURE.with(|c| *c.borrow_mut() = Some(Vec::new()));
    let _close = Close;
    let result = f();
    let captured = CAPTURE.with(|c| c.borrow_mut().take()).unwrap_or_default();
    (result, captured)
}

/// Tra `failures`, i comandi il cui errore compare in `error` (il testo mostrato all'utente, anche se avvolto
/// in un messaggio più ampio). Vuoto se l'errore non viene da un comando `git` (I/O, validazioni…), anche se nella
/// stessa operazione un altro comando era fallito ed era stato gestito.
pub fn behind(error: &str, failures: &[Arc<CommandFailure>]) -> Vec<Arc<CommandFailure>> {
    let error = crate::cli::redact(error);
    failures
        .iter()
        .filter(|f| !f.message.is_empty() && error.contains(&f.message))
        .cloned()
        .collect()
}

/// Registra un comando fallito, se c'è una [`capture`] attiva. `stderr`: righe come lette (progresso compreso).
pub(crate) fn record(args: &[&str], message: &str, stderr: &[String], stdout: &[u8]) {
    let active = CAPTURE.with(|c| c.borrow().is_some());
    if !active {
        return;
    }
    let failure = Arc::new(CommandFailure {
        command: crate::cli::redact(&command_line(args)),
        message: crate::cli::redact(message),
        output: crate::cli::redact(&output(stderr, stdout)),
    });
    CAPTURE.with(|c| {
        if let Some(captured) = c.borrow_mut().as_mut() {
            captured.push(failure);
        }
    });
}

/// `git` e gli argomenti, quelli con spazi o vuoti tra virgolette (da poterli copiare in un terminale).
fn command_line(args: &[&str]) -> String {
    let mut line = String::from("git");
    for a in args {
        line.push(' ');
        if a.is_empty() || a.contains(char::is_whitespace) || a.contains('"') {
            line.push('"');
            line.push_str(&a.replace('"', "\\\""));
            line.push('"');
        } else {
            line.push_str(a);
        }
    }
    line
}

/// Le righe di progresso (`Writing objects:  45% (9/20)`) arrivano a decine per fase: se ne tiene l'ultima di
/// ogni sequenza, come la mostrerebbe un terminale.
fn output(stderr: &[String], stdout: &[u8]) -> String {
    let phase = |l: &str| {
        l.contains('%')
            .then(|| l.split(':').next().unwrap_or(l).to_owned())
    };
    let mut text = String::new();
    for (i, line) in stderr.iter().enumerate() {
        let next_same_phase = stderr
            .get(i + 1)
            .is_some_and(|n| phase(line).is_some() && phase(line) == phase(n));
        if !next_same_phase {
            text.push_str(line);
            text.push('\n');
        }
    }
    let stdout = String::from_utf8_lossy(stdout);
    if !stdout.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(stdout.trim_end());
        text.push('\n');
    }
    if text.len() > MAX_OUTPUT {
        let mut cut = text.len() - MAX_OUTPUT;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        text = format!("…\n{}", &text[cut..]);
    }
    text
}
