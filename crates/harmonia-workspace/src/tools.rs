//! Comandi personalizzati e variabili d'ambiente globali, di un workspace o di un repository.
//!
//! Sono personali (in `workspaces.toml`, non nel manifest condiviso): percorsi come `JAVA_HOME` dipendono dalla
//! macchina. Le variabili globali (solo variabili, dalle Impostazioni) valgono per ogni comando; il workspace
//! aggiunge comandi e variabili, il repository aggiunge comandi e sovrascrive variabili con lo stesso nome. I valori
//! possono citare altre variabili con `${NOME}`: quelle già definite prima (globali, workspace, repo, nell'ordine
//! scritto) o, se mancano, quelle dell'ambiente di Harmonia.

use std::path::PathBuf;

use harmonia_i18n::tr;
use serde::{Deserialize, Serialize};

/// Comando con nome, eseguito dalla shell del sistema nella cartella del repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCommand {
    pub name: String,
    pub command: String,
}

/// Variabile d'ambiente impostata per i comandi; il valore può contenere `${ALTRA}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// Comandi e variabili di un livello (workspace o repository).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tools {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<EnvVar>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CustomCommand>,
}

impl Tools {
    pub fn is_empty(&self) -> bool {
        self.env.is_empty() && self.commands.is_empty()
    }
}

/// Comandi e variabili di un repository, identificato dal percorso: valgono sia da repo singolo sia in ogni
/// workspace che lo contiene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoTools {
    pub path: PathBuf,
    #[serde(flatten)]
    pub tools: Tools,
}

/// Nomi di variabile confrontati senza maiuscole su Windows, dove l'ambiente non le distingue (`Path` = `PATH`).
pub fn same_var(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Risolve le variabili dei livelli (dal più generale al più specifico) in coppie da passare al processo.
///
/// Ogni `${NOME}` si espande con il valore già risolto della variabile o, se non è definita nei livelli, con
/// `base` (di solito l'ambiente del processo); un nome sconosciuto diventa vuoto, come in una shell. Una variabile
/// ridefinita in un livello successivo prende il nuovo valore, che può citare quello precedente
/// (`PATH = "${JAVA_HOME}/bin:${PATH}"`). Le variabili con un nome non valido ([`check_var_name`]: vuoto, con `=`
/// o spazi, magari scritto a mano nel file) si ignorano: farebbero fallire l'avvio di ogni comando.
pub fn resolve_env(levels: &[&[EnvVar]], base: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for var in levels.iter().flat_map(|l| l.iter()) {
        let name = var.name.trim();
        if check_var_name(name).is_some() {
            continue;
        }
        let value = expand(&var.value, |key| {
            out.iter()
                .find(|(n, _)| same_var(n, key))
                .map(|(_, v)| v.clone())
                .or_else(|| base(key))
        });
        match out.iter_mut().find(|(n, _)| same_var(n, name)) {
            Some(slot) => slot.1 = value,
            None => out.push((name.to_owned(), value)),
        }
    }
    out
}

/// Sostituisce ogni `${NOME}` di `text` con `lookup(NOME)` (vuoto se `None`). Un `${` senza `}` resta com'è.
fn expand(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        out.push_str(&lookup(after[..end].trim()).unwrap_or_default());
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Comandi disponibili in un repository: prima quelli del repo, poi quelli del workspace con un nome diverso
/// (un comando del repo con lo stesso nome sostituisce quello del workspace).
pub fn commands_for<'a>(workspace: Option<&'a Tools>, repo: Option<&'a Tools>) -> Vec<&'a CustomCommand> {
    let own: Vec<&CustomCommand> = repo.map(|t| t.commands.iter().collect()).unwrap_or_default();
    let inherited = workspace
        .into_iter()
        .flat_map(|t| t.commands.iter())
        .filter(|c| !own.iter().any(|o| o.name == c.name));
    own.iter().copied().chain(inherited).collect()
}

/// Motivo per cui `name` non va bene come nome di variabile d'ambiente; `None` se è valido.
pub fn check_var_name(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        Some(tr().tools_name_empty())
    } else if name.chars().any(|c| c == '=' || c == '\0' || c.is_whitespace()) {
        Some(tr().tools_var_name_invalid())
    } else {
        None
    }
}

/// Motivo per cui `name` non va bene come nome di comando, dati gli altri nomi dello stesso livello (senza
/// `name` stesso); `None` se è valido.
pub fn check_command_name<'a>(name: &str, others: impl IntoIterator<Item = &'a str>) -> Option<&'static str> {
    let name = name.trim();
    if name.is_empty() {
        Some(tr().tools_name_empty())
    } else if others.into_iter().any(|o| o.trim() == name) {
        Some(tr().tools_command_duplicate())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var(name: &str, value: &str) -> EnvVar {
        EnvVar {
            name: name.into(),
            value: value.into(),
        }
    }

    fn cmd(name: &str, command: &str) -> CustomCommand {
        CustomCommand {
            name: name.into(),
            command: command.into(),
        }
    }

    fn env(name: &str) -> Option<String> {
        (name == "PATH").then(|| "/usr/bin".to_owned())
    }

    #[test]
    fn references_earlier_variables_and_the_environment() {
        let ws = [var("JAVA_HOME", "/opt/jdk21")];
        let repo = [var("PATH", "${JAVA_HOME}/bin:${PATH}"), var("X", "${MISSING}-a")];
        let out = resolve_env(&[&ws, &repo], env);
        assert_eq!(
            out,
            [
                ("JAVA_HOME".to_owned(), "/opt/jdk21".to_owned()),
                ("PATH".to_owned(), "/opt/jdk21/bin:/usr/bin".to_owned()),
                ("X".to_owned(), "-a".to_owned()),
            ]
        );
    }

    #[test]
    fn repo_overrides_workspace_and_can_extend_it() {
        let ws = [var("OPTS", "-Xmx1g"), var("JAVA_HOME", "/opt/jdk17")];
        let repo = [var("JAVA_HOME", "/opt/jdk21"), var("OPTS", "${OPTS} -ea")];
        let out = resolve_env(&[&ws, &repo], |_| None);
        assert_eq!(
            out,
            [
                ("OPTS".to_owned(), "-Xmx1g -ea".to_owned()),
                ("JAVA_HOME".to_owned(), "/opt/jdk21".to_owned()),
            ]
        );
    }

    #[test]
    fn global_variables_come_first_and_can_be_overridden() {
        let global = [var("JAVA_HOME", "/opt/jdk17"), var("TOKEN", "abc")];
        let ws = [var("JAVA_BIN", "${JAVA_HOME}/bin")];
        let repo = [var("JAVA_HOME", "/opt/jdk21")];
        let out = resolve_env(&[&global, &ws, &repo], |_| None);
        assert_eq!(
            out,
            [
                ("JAVA_HOME".to_owned(), "/opt/jdk21".to_owned()),
                ("TOKEN".to_owned(), "abc".to_owned()),
                ("JAVA_BIN".to_owned(), "/opt/jdk17/bin".to_owned()),
            ]
        );
    }

    #[test]
    fn unclosed_reference_and_invalid_names_are_kept_or_ignored() {
        let vars = [var("A", "x${B"), var(" ", "ignored"), var("X=Y", "ignored")];
        assert_eq!(
            resolve_env(&[&vars], |_| None),
            [("A".to_owned(), "x${B".to_owned())]
        );
    }

    #[cfg(windows)]
    #[test]
    fn names_ignore_case_on_windows() {
        let vars = [var("Path", "C:\\jdk\\bin;${PATH}")];
        let out = resolve_env(&[&vars], |n| (n == "PATH").then(|| "C:\\Windows".to_owned()));
        assert_eq!(out, [("Path".to_owned(), "C:\\jdk\\bin;C:\\Windows".to_owned())]);
    }

    #[test]
    fn repo_commands_come_first_and_replace_same_names() {
        let ws = Tools {
            commands: vec![cmd("build", "mvn package"), cmd("test", "mvn test")],
            ..Tools::default()
        };
        let repo = Tools {
            commands: vec![cmd("build", "gradle build"), cmd("run", "gradle run")],
            ..Tools::default()
        };
        let names: Vec<_> = commands_for(Some(&ws), Some(&repo))
            .iter()
            .map(|c| c.command.as_str())
            .collect();
        assert_eq!(names, ["gradle build", "gradle run", "mvn test"]);
        assert_eq!(commands_for(None, None).len(), 0);
    }

    #[test]
    fn names_are_checked() {
        assert!(check_var_name("JAVA_HOME").is_none());
        assert!(check_var_name("").is_some());
        assert!(check_var_name("A=B").is_some());
        assert!(check_var_name("A B").is_some());
        assert!(check_command_name("build", ["test"]).is_none());
        assert!(check_command_name("build", ["build "]).is_some());
        assert!(check_command_name("  ", []).is_some());
    }
}
