//! Nomi di branch, tag e remote: regole di git e spiegazione sotto il campo quando un nome non va bene.

use egui::RichText;
use harmonia_i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// Branch o tag: per git valgono le stesse regole.
    Ref,
    Remote,
}

impl NameKind {
    /// Nome accettabile per git (`git check-ref-format`, regole principali).
    pub fn accepts(self, name: &str) -> bool {
        let n = name.trim();
        !matches!(n, "" | "@" | "HEAD")
            && !n.starts_with('-')
            && !n.ends_with('.')
            && !n.contains("..")
            && !n.contains("@{")
            // Ogni parte tra le `/`: non vuota, senza punto iniziale né `.lock` finale.
            && n.split('/')
                .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
            && !n
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
            // Git accetta la `/` nei remote, ma confonde `remote/branch`.
            && (self == Self::Ref || !n.contains('/'))
    }

    fn invalid(self) -> &'static str {
        match self {
            Self::Ref => tr().branch_invalid_name(),
            Self::Remote => tr().remote_invalid_name(),
        }
    }
}

/// `true` se `name` si può usare; altrimenti mostra perché (niente se è ancora vuoto). `taken`: il motivo, se il nome
/// c'è già.
pub fn check(ui: &mut egui::Ui, name: &str, kind: NameKind, taken: Option<&str>) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    let problem = if kind.accepts(name) {
        taken
    } else {
        Some(kind.invalid())
    };
    if let Some(problem) = problem {
        let warning = harmonia_theme::current(ui.ctx()).ui.warning;
        ui.label(RichText::new(problem).small().color(warning));
    }
    problem.is_none()
}
