//! Editor delle regole che escludono file da Git: il `.gitignore` alla radice del repository (condiviso con chi
//! clona) o `.git/info/exclude` (solo su questo computer).
//!
//! Lettura e scrittura del file in background (nessuna I/O sul thread UI). Le regole proposte dalla working copy
//! ("Ignora questo file") si aggiungono al testo caricato e restano da salvare: si vedono prima di scriverle.

use std::path::{Path, PathBuf};

use egui::RichText;
use harmonia_core::repo::{GitPath, RepoHandle};
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::task::Task;
use crate::text_menu::TextMenuExt;

/// File di regole modificato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoreFile {
    /// `.gitignore` alla radice della working tree: entra nei commit.
    Shared,
    /// `.git/info/exclude`: vale solo per questa copia del repository.
    Local,
}

impl IgnoreFile {
    fn path(self, repo: &RepoHandle) -> Option<PathBuf> {
        match self {
            Self::Shared => repo.work_dir.as_ref().map(|w| w.join(".gitignore")),
            Self::Local => Some(repo.common_dir.join("info").join("exclude")),
        }
    }
}

#[derive(Debug)]
pub struct GitignoreEditor {
    repo: RepoHandle,
    file: IgnoreFile,
    text: String,
    /// Contenuto sul disco (per sapere se ci sono modifiche da salvare).
    saved: String,
    /// Sul disco le righe finiscono con CRLF: nell'editor sono LF, e si ripristina salvando.
    crlf: bool,
    /// Regole da aggiungere appena il file è letto.
    pending: Vec<String>,
    loading: Option<Task<Result<String, String>>>,
    saving: Option<Task<Result<String, String>>>,
    error: Option<String>,
    /// Il file c'è ma non si è potuto leggere: niente modifiche, salvando lo si sovrascriverebbe.
    unreadable: bool,
}

/// Esito del frame per la vista del repo.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub close: bool,
    /// Il file è stato scritto: lo stato dei file va riletto.
    pub saved: bool,
}

impl GitignoreEditor {
    /// Apre il `.gitignore` del repository (o `info/exclude` in un repository senza working tree), aggiungendo
    /// `rules` in fondo.
    pub fn open(repo: RepoHandle, rules: Vec<String>, ctx: &egui::Context) -> Self {
        let file = if repo.work_dir.is_some() {
            IgnoreFile::Shared
        } else {
            IgnoreFile::Local
        };
        let mut editor = Self {
            repo,
            file,
            text: String::new(),
            saved: String::new(),
            crlf: false,
            pending: rules,
            loading: None,
            saving: None,
            error: None,
            unreadable: false,
        };
        editor.load(ctx);
        editor
    }

    /// Aggiunge regole al testo (o al file da caricare, se la lettura è in corso).
    pub fn add_rules(&mut self, rules: Vec<String>) {
        if self.loading.is_some() || self.unreadable {
            self.pending.extend(rules);
        } else {
            append_rules(&mut self.text, &rules);
        }
    }

    fn load(&mut self, ctx: &egui::Context) {
        let Some(path) = self.file.path(&self.repo) else {
            return;
        };
        self.error = None;
        // Il testo dell'altro file non deve restare se la lettura di questo fallisce.
        self.text.clear();
        self.saved.clear();
        self.unreadable = false;
        self.crlf = false;
        self.loading = Some(Task::spawn("gitignore-read", ctx, move || {
            match std::fs::read(&path) {
                Ok(bytes) => String::from_utf8(bytes).map_err(|_| tr().wc_binary_or_not_utf8().to_owned()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
                Err(e) => Err(e.to_string()),
            }
        }));
    }

    fn save(&mut self, ctx: &egui::Context) {
        let Some(path) = self.file.path(&self.repo) else {
            return;
        };
        let (text, crlf) = (self.text.clone(), self.crlf);
        self.error = None;
        self.saving = Some(Task::spawn("gitignore-write", ctx, move || {
            let result = if crlf {
                // Un testo incollato può avere già dei CRLF.
                write(&path, &text.replace("\r\n", "\n").replace('\n', "\r\n"))
            } else {
                write(&path, &text)
            };
            result.map_err(|e| e.to_string())?;
            Ok(text)
        }));
    }

    /// Regole scritte e non ancora salvate.
    pub fn dirty(&self) -> bool {
        self.loading.is_none() && self.text != self.saved
    }

    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> Outcome {
        let mut outcome = Outcome::default();
        if let Some(result) = self.loading.as_ref().and_then(Task::take) {
            self.loading = None;
            match result {
                Ok(text) => {
                    self.crlf = all_crlf(&text);
                    let text = if self.crlf {
                        text.replace("\r\n", "\n")
                    } else {
                        text
                    };
                    self.saved.clone_from(&text);
                    self.text = text;
                    let rules = std::mem::take(&mut self.pending);
                    append_rules(&mut self.text, &rules);
                }
                Err(e) => {
                    self.error = Some(e);
                    self.unreadable = true;
                }
            }
        }
        if let Some(result) = self.saving.as_ref().and_then(Task::take) {
            self.saving = None;
            match result {
                Ok(text) => {
                    self.saved = text;
                    outcome.saved = true;
                    outcome.close = true;
                }
                Err(e) => self.error = Some(tr().gitignore_save_failed(&e)),
            }
        }

        let muted = theme.ui.text_muted;
        let busy = self.loading.is_some() || self.saving.is_some();
        let dirty = self.dirty();
        let modal = egui::Modal::new(egui::Id::unique("gitignore-editor")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(tr().gitignore_title());
            ui.horizontal(|ui| {
                let has_work_dir = self.repo.work_dir.is_some();
                for (file, label, help) in [
                    (IgnoreFile::Shared, ".gitignore", tr().gitignore_shared_help()),
                    (
                        IgnoreFile::Local,
                        ".git/info/exclude",
                        tr().gitignore_local_help(),
                    ),
                ] {
                    let enabled = !busy && !dirty && (file == IgnoreFile::Local || has_work_dir);
                    let response = ui
                        .add_enabled(
                            enabled,
                            egui::Button::selectable(self.file == file, RichText::new(label).monospace()),
                        )
                        .on_hover_text(help)
                        .on_disabled_hover_text(if dirty { tr().gitignore_save_first() } else { help });
                    if response.clicked() && self.file != file {
                        self.file = file;
                        self.load(ui.ctx());
                    }
                }
            });
            ui.label(
                RichText::new(match self.file {
                    IgnoreFile::Shared => tr().gitignore_shared_help(),
                    IgnoreFile::Local => tr().gitignore_local_help(),
                })
                .small()
                .color(muted),
            );
            ui.add_space(4.0);
            if self.loading.is_some() {
                ui.label(RichText::new(tr().detail_loading()).color(muted));
            } else if !self.unreadable {
                egui::ScrollArea::vertical()
                    .max_height(crate::layout::modal_list_height(ui, 360.0, 120.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.text)
                                .code_editor()
                                .hint_text(tr().gitignore_empty_hint())
                                .desired_rows(16)
                                .desired_width(f32::INFINITY),
                        )
                        .text_menu();
                    });
            }
            ui.label(RichText::new(tr().gitignore_syntax()).small().color(muted));
            if let Some(e) = &self.error {
                ui.label(RichText::new(e).color(theme.ui.error));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!busy && dirty, egui::Button::new(tr().gitignore_save()))
                    .clicked()
                {
                    self.save(ui.ctx());
                }
                if ui.button(tr().cancel()).clicked() {
                    outcome.close = true;
                }
                if self.saving.is_some() {
                    ui.spinner();
                }
            });
        });
        // Esc o clic fuori: si chiude solo se non c'è niente da perdere.
        if modal.should_close() && !self.dirty() && self.saving.is_none() {
            outcome.close = true;
        }
        outcome
    }
}

/// Tutte le righe finiscono con CRLF. Un file con fini riga miste si lascia com'è.
fn all_crlf(text: &str) -> bool {
    let crlf = text.matches("\r\n").count();
    crlf > 0 && crlf == text.matches('\n').count()
}

/// Scrive il file, creando la cartella se manca (`info/` non esiste in tutti i repository).
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

/// Aggiunge in fondo le regole che non ci sono già, ciascuna su una riga.
fn append_rules(text: &mut String, rules: &[String]) {
    for rule in rules {
        if text.lines().any(|l| l.trim_end() == rule) {
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(rule);
        text.push('\n');
    }
}

/// Regola che corrisponde esattamente a un path della working tree (ancorata alla radice, caratteri speciali
/// protetti). Per una cartella aggiunge `/`.
pub fn exact_rule(path: &str, dir: bool) -> String {
    let mut rule = String::from("/");
    for (i, c) in path.chars().enumerate() {
        let special = matches!(c, '*' | '?' | '[' | ']' | '\\') || (i == 0 && matches!(c, '!' | '#'));
        if special {
            rule.push('\\');
        }
        rule.push(c);
    }
    // Spazi finali: git li ignora se non protetti.
    if rule.ends_with(' ') {
        let trimmed = rule.trim_end_matches(' ').len();
        let spaces = rule.len() - trimmed;
        rule.truncate(trimmed);
        rule.push_str(&"\\ ".repeat(spaces));
    }
    if dir {
        rule.push('/');
    }
    rule
}

/// Regole proposte per un file non tracciato: il file stesso, la sua estensione, la sua cartella.
pub fn suggestions(path: &GitPath) -> Vec<(String, String)> {
    let full = path.display().into_owned();
    // Una cartella non tracciata compare con la `/` finale.
    let is_dir = full.ends_with('/');
    let full = full.trim_end_matches('/');
    let name = full.rsplit('/').next().unwrap_or(full);
    let mut out = vec![(tr().gitignore_exact(name), exact_rule(full, is_dir))];
    if !is_dir
        && let Some((stem, ext)) = name.rsplit_once('.')
        && !stem.is_empty()
        && !ext.is_empty()
        && ext
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        out.push((tr().gitignore_extension(ext), format!("*.{ext}")));
    }
    if let Some((dir, _)) = full.rsplit_once('/') {
        out.push((tr().gitignore_folder(dir), exact_rule(dir, true)));
    }
    out
}
