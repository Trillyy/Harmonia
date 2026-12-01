//! Editor di temi in-app (PLAN.md M5b): anteprima live su tutta l'app, duplica / importa / esporta / elimina,
//! controllo del contrasto WCAG.
//!
//! I temi integrati non si modificano: si duplicano. Una bozza contiene solo ciò che si sovrascrive; il resto si
//! eredita (`extends`). Le modifiche si vedono subito su tutta l'interfaccia ma arrivano su disco solo con
//! "Salva"; chiudendo senza salvare si torna al tema attivo.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Color32, RichText};
use harmonia_theme::edit::{ThemeDraft, contrast_report, to_hex, token_color};
use harmonia_theme::{
    Density, Diagnostic, DiffColors, RefTokens, StatusTokens, Theme, ThemeKind, ThemeSet, UiTokens, parse_hex,
};

use crate::theme_preview;

/// Larghezza della colonna di anteprima.
const PREVIEW_W: f32 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Palette,
    Ui,
    StatusRefs,
    Diff,
    Graph,
    Text,
    Contrast,
}

/// Cosa l'app deve fare dopo un frame dell'editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorEvent {
    /// L'anteprima è cambiata (o è stata tolta): reinstallare i temi.
    PreviewChanged,
    /// Tema salvato: renderlo attivo per il suo tipo.
    Saved {
        id: String,
        kind: ThemeKind,
    },
    /// Tema utente eliminato.
    Deleted(String),
    Closed,
}

#[derive(Debug)]
pub struct ThemeEditor {
    themes_dir: PathBuf,
    selected: String,
    /// Bozza del tema utente selezionato (`None` per un tema integrato).
    draft: Option<ThemeDraft>,
    /// Ultima versione salvata della bozza, per sapere se ci sono modifiche.
    saved: Option<ThemeDraft>,
    preview_set: Option<ThemeSet>,
    preview: Option<Arc<Theme>>,
    diagnostics: Vec<Diagnostic>,
    /// Testo in modifica dei campi (sezione, chiave).
    buffers: HashMap<(String, String), String>,
    tab: Tab,
    import_text: String,
    show_import: bool,
    confirm_delete: bool,
    message: Option<(bool, String)>,
}

impl ThemeEditor {
    /// Si apre sul tema attivo per la modalità corrente.
    pub fn new(themes_dir: PathBuf, set: &ThemeSet, active: &str) -> Self {
        let mut editor = Self {
            themes_dir,
            selected: String::new(),
            draft: None,
            saved: None,
            preview_set: None,
            preview: None,
            diagnostics: Vec::new(),
            buffers: HashMap::new(),
            tab: Tab::Ui,
            import_text: String::new(),
            show_import: false,
            confirm_delete: false,
            message: None,
        };
        editor.select(set, active);
        editor
    }

    /// Apre una scheda per nome (sviluppo: `HARMONIA_START_VIEW=theme-editor:contrast`).
    pub fn open_tab(&mut self, name: &str) {
        if name == "contrast" {
            self.tab = Tab::Contrast;
        }
    }

    /// Tema da mostrare a tutta l'app mentre l'editor è aperto.
    pub fn preview(&self) -> Option<Arc<Theme>> {
        self.preview.clone()
    }

    fn dirty(&self) -> bool {
        self.draft != self.saved
    }

    fn select(&mut self, set: &ThemeSet, id: &str) {
        self.selected = id.to_owned();
        self.draft = set
            .get(id)
            .filter(|s| !s.is_builtin())
            .map(ThemeDraft::from_source);
        self.saved = self.draft.clone();
        self.buffers.clear();
        self.confirm_delete = false;
        self.refresh(set);
    }

    /// Ricalcola anteprima e diagnostica dalla bozza (o dal tema integrato selezionato).
    fn refresh(&mut self, set: &ThemeSet) {
        let kind = set.kind_of(&self.selected).unwrap_or(ThemeKind::Dark);
        let preview_set = match &self.draft {
            Some(draft) => match draft.source(&self.themes_dir) {
                Ok((source, diags)) => {
                    self.diagnostics = diags;
                    set.with_source(source)
                }
                Err(d) => {
                    self.diagnostics = vec![d];
                    set.clone()
                }
            },
            None => {
                self.diagnostics.clear();
                set.clone()
            }
        };
        let (theme, diags) = preview_set.resolve(&self.selected, kind);
        self.diagnostics.extend(diags);
        self.preview = Some(theme);
        self.preview_set = Some(preview_set);
    }

    /// Una frame della finestra. `set` è l'insieme di temi caricato dall'app.
    pub fn show(&mut self, ctx: &egui::Context, set: &ThemeSet, theme: &Theme) -> Option<EditorEvent> {
        let mut open = true;
        let mut event = None;
        egui::Window::new("Editor dei temi")
            .open(&mut open)
            .default_size([900.0, 640.0])
            .max_width((ctx.content_rect().width() - 40.0).max(600.0))
            .max_height((ctx.content_rect().height() - 40.0).max(400.0))
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| event = self.contents(ui, set, theme));
        if !open {
            self.preview = None;
            return Some(EditorEvent::Closed);
        }
        event
    }

    fn contents(&mut self, ui: &mut egui::Ui, set: &ThemeSet, theme: &Theme) -> Option<EditorEvent> {
        let muted = theme.ui.text_muted;
        let before = self.draft.clone();
        let mut event = None;

        // --- Scelta del tema e azioni ---
        ui.horizontal(|ui| {
            ui.label("Tema");
            let current_name = set
                .get(&self.selected)
                .map_or(self.selected.clone(), |s| s.name.clone());
            let mut chosen = None;
            ui.add_enabled_ui(!self.dirty(), |ui| {
                egui::ComboBox::from_id_salt("theme-editor-pick")
                    .selected_text(current_name)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for s in set.iter() {
                            let label = if s.is_builtin() {
                                format!("{} (integrato)", s.name)
                            } else {
                                s.name.clone()
                            };
                            if ui.selectable_label(s.id == self.selected, label).clicked() {
                                chosen = Some(s.id.clone());
                            }
                        }
                    });
            })
            .response
            .on_disabled_hover_text("Salva o annulla le modifiche prima di cambiare tema");
            if let Some(id) = chosen {
                self.select(set, &id);
                event = Some(EditorEvent::PreviewChanged);
            }
            let dirty = self.dirty();
            if ui
                .add_enabled(!dirty, egui::Button::new("Duplica"))
                .on_hover_text("Nuovo tema utente che eredita da questo")
                .on_disabled_hover_text("Salva o annulla le modifiche prima")
                .clicked()
            {
                let name = format!(
                    "{} (copia)",
                    set.get(&self.selected).map_or("Tema", |s| s.name.as_str())
                );
                let draft = ThemeDraft::duplicate(set, &self.selected, &name);
                self.selected = draft.id.clone();
                self.draft = Some(draft);
                self.saved = None; // mai salvato
                self.buffers.clear();
                self.message = Some((true, "Duplicato: modifica e salva per crearlo".into()));
            }
            if ui
                .button("Importa…")
                .on_hover_text("Incolla il TOML di un tema")
                .clicked()
            {
                self.show_import = !self.show_import;
            }
            let toml = self.draft.as_ref().map(ThemeDraft::to_toml);
            if ui
                .add_enabled(toml.is_some(), egui::Button::new("Esporta"))
                .on_hover_text("Copia il TOML del tema negli appunti")
                .on_disabled_hover_text(
                    "I temi integrati sono già inclusi in Harmonia: duplicali per esportarli",
                )
                .clicked()
                && let Some(text) = toml
            {
                ui.ctx().copy_text(text);
                self.message = Some((true, "TOML copiato negli appunti".into()));
            }
            if ui.button("Apri cartella temi").clicked() {
                crate::open_in_file_manager(&self.themes_dir);
            }
        });

        if self.show_import {
            ui.group(|ui| {
                ui.label(RichText::new("Incolla qui il TOML del tema").small().color(muted));
                ui.add(
                    egui::TextEdit::multiline(&mut self.import_text)
                        .code_editor()
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    if ui.button("Importa").clicked() {
                        match ThemeDraft::import(set, &self.import_text) {
                            Ok(draft) => {
                                self.selected = draft.id.clone();
                                self.draft = Some(draft);
                                self.saved = None;
                                self.buffers.clear();
                                self.show_import = false;
                                self.import_text.clear();
                                self.message =
                                    Some((true, "Importato: controlla l'anteprima e salva".into()));
                            }
                            Err(e) => self.message = Some((false, format!("Importazione non riuscita: {e}"))),
                        }
                    }
                    if ui.button("Chiudi").clicked() {
                        self.show_import = false;
                    }
                });
            });
        }

        // --- Nome e stato ---
        let is_new = self.saved.is_none() && self.draft.is_some();
        ui.horizontal(|ui| match &mut self.draft {
            None => {
                ui.label(
                    RichText::new(
                        "Tema integrato: non modificabile. Usa «Duplica» per crearne una versione tua.",
                    )
                    .color(muted),
                );
            }
            Some(draft) => {
                ui.label("Nome");
                let mut name = draft.name().to_owned();
                if ui
                    .add(egui::TextEdit::singleline(&mut name).desired_width(220.0))
                    .changed()
                {
                    draft.set_name(&name);
                }
                ui.label(
                    RichText::new(format!("file: {}.toml", draft.id))
                        .small()
                        .color(muted),
                );
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Palette, "Palette"),
                (Tab::Ui, "Interfaccia"),
                (Tab::StatusRefs, "Stato e ref"),
                (Tab::Diff, "Diff"),
                (Tab::Graph, "Grafo"),
                (Tab::Text, "Testo"),
                (Tab::Contrast, "Contrasto"),
            ] {
                ui.selectable_value(&mut self.tab, tab, label);
            }
        });
        ui.separator();

        let footer_h = 40.0;
        let body_h = (ui.available_height() - footer_h).clamp(260.0, 560.0);
        ui.horizontal_top(|ui| {
            let top_down = egui::Layout::top_down(egui::Align::Min);
            let editor_w = (ui.available_width() - PREVIEW_W - 16.0).max(360.0);
            ui.allocate_ui_with_layout(egui::vec2(editor_w, body_h), top_down, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("theme-editor-body")
                    .show(ui, |ui| {
                        ui.set_min_width(editor_w - 16.0);
                        self.tab_contents(ui, theme);
                    });
            });
            ui.separator();
            ui.allocate_ui_with_layout(egui::vec2(PREVIEW_W, body_h), top_down, |ui| {
                ui.set_max_width(PREVIEW_W);
                if let Some(p) = &self.preview {
                    theme_preview::show(ui, p);
                }
                if !self.diagnostics.is_empty() {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt("theme-editor-diags")
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for d in &self.diagnostics {
                                ui.label(RichText::new(&d.message).small().color(theme.ui.warning));
                            }
                        });
                }
            });
        });

        // --- Salvataggio ---
        ui.separator();
        ui.horizontal(|ui| {
            let can_save = self.draft.is_some() && (self.dirty() || is_new);
            if ui
                .add_enabled(can_save, egui::Button::new("Salva e usa"))
                .clicked()
                && let Some(draft) = &self.draft
            {
                match draft.save(&self.themes_dir) {
                    Ok(path) => {
                        self.saved = self.draft.clone();
                        let kind = self.preview.as_ref().map_or(ThemeKind::Dark, |t| t.kind);
                        self.message = Some((true, format!("Salvato in {}", path.display())));
                        event = Some(EditorEvent::Saved {
                            id: draft.id.clone(),
                            kind,
                        });
                    }
                    Err(e) => self.message = Some((false, format!("Salvataggio non riuscito: {e}"))),
                }
            }
            if ui
                .add_enabled(self.dirty() && !is_new, egui::Button::new("Annulla modifiche"))
                .clicked()
            {
                self.draft = self.saved.clone();
                self.buffers.clear();
            }
            let deletable = self.draft.is_some() && !is_new;
            if deletable {
                let label = if self.confirm_delete {
                    "Conferma eliminazione"
                } else {
                    "Elimina…"
                };
                if ui.button(RichText::new(label).color(theme.ui.error)).clicked() {
                    if self.confirm_delete {
                        let id = self.selected.clone();
                        let path = self.themes_dir.join(format!("{id}.toml"));
                        match std::fs::remove_file(&path) {
                            Ok(()) => event = Some(EditorEvent::Deleted(id)),
                            Err(e) => self.message = Some((false, format!("Eliminazione non riuscita: {e}"))),
                        }
                        self.confirm_delete = false;
                    } else {
                        self.confirm_delete = true;
                    }
                }
            }
            if let Some((ok, text)) = &self.message {
                let color = if *ok { muted } else { theme.ui.error };
                ui.label(RichText::new(text).small().color(color));
            }
        });

        if self.draft != before {
            self.message = None;
            self.confirm_delete = false;
            self.refresh(set);
            return Some(EditorEvent::PreviewChanged);
        }
        if matches!(event, Some(EditorEvent::Deleted(_))) {
            let fallback = set.kind_of(&self.selected).unwrap_or(ThemeKind::Dark).base_id();
            self.select(set, fallback);
        }
        event
    }

    fn tab_contents(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        match self.tab {
            Tab::Palette => {
                let entries = self
                    .preview_set
                    .as_ref()
                    .map(|s| s.palette(&self.selected))
                    .unwrap_or_default();
                ui.label(
                    RichText::new("Colori di base: i token che li usano ($nome) cambiano insieme.")
                        .small()
                        .color(theme.ui.text_muted),
                );
                for e in entries {
                    self.token_row(ui, theme, "palette", &e.name, e.color);
                }
            }
            Tab::Ui => self.color_rows(ui, theme, UiTokens::SECTION, UiTokens::KEYS),
            Tab::StatusRefs => {
                self.color_rows(ui, theme, StatusTokens::SECTION, StatusTokens::KEYS);
                ui.add_space(8.0);
                self.color_rows(ui, theme, RefTokens::SECTION, RefTokens::KEYS);
            }
            Tab::Diff => {
                self.color_rows(ui, theme, DiffColors::SECTION, DiffColors::KEYS);
                ui.add_space(8.0);
                self.syntax_row(ui, theme);
            }
            Tab::Graph => {
                self.color_rows(ui, theme, "graph", &["head"]);
                self.lanes_row(ui, theme);
            }
            Tab::Text => self.text_rows(ui, theme),
            Tab::Contrast => self.contrast(ui, theme),
        }
    }

    fn color_rows(&mut self, ui: &mut egui::Ui, theme: &Theme, section: &str, keys: &[&str]) {
        ui.label(
            RichText::new(format!("[{section}]"))
                .monospace()
                .color(theme.ui.text_muted),
        );
        for key in keys {
            let color = self.preview.as_ref().and_then(|p| token_color(p, section, key));
            self.token_row(ui, theme, section, key, color);
        }
    }

    /// Valore grezzo effettivo e tema che lo definisce.
    fn raw(&self, section: &str, key: &str) -> (String, String) {
        self.preview_set
            .as_ref()
            .and_then(|s| s.raw(&self.selected, section, key))
            .map(|r| (r.text, r.defined_in))
            .unwrap_or_default()
    }

    /// Riga di un token colore: campione con selettore, valore (`#hex` o `$palette`), origine, "eredita".
    fn token_row(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        section: &str,
        key: &str,
        color: Option<Color32>,
    ) {
        let (raw, defined_in) = self.raw(section, key);
        let editable = self.draft.is_some();
        let overridden = defined_in == self.selected && editable;
        let buf_key = (section.to_owned(), key.to_owned());
        ui.horizontal(|ui| {
            let label = RichText::new(key).monospace();
            let label = if overridden { label.strong() } else { label };
            ui.allocate_ui_with_layout(
                egui::vec2(160.0, 18.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(160.0);
                    ui.add(egui::Label::new(label).truncate());
                },
            );
            let mut c = color.unwrap_or(Color32::TRANSPARENT);
            let picker = ui.add_enabled_ui(editable, |ui| {
                egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::OnlyBlend)
            });
            if picker.inner.changed()
                && let Some(d) = &mut self.draft
            {
                d.set(section, key, &to_hex(c));
                self.buffers.remove(&buf_key);
            }
            let buf = self.buffers.entry(buf_key.clone()).or_insert_with(|| raw.clone());
            let edit = ui.add_enabled(
                editable,
                egui::TextEdit::singleline(buf)
                    .desired_width(150.0)
                    .font(egui::TextStyle::Monospace),
            );
            if edit.changed()
                && valid_color_text(buf)
                && let Some(d) = &mut self.draft
            {
                d.set(section, key, buf.trim());
            }
            if edit.lost_focus() {
                self.buffers.remove(&buf_key);
            }
            if overridden {
                if ui
                    .small_button("eredita")
                    .on_hover_text("Togli la modifica: torna al valore ereditato")
                    .clicked()
                    && let Some(d) = &mut self.draft
                {
                    d.unset(section, key);
                    self.buffers.remove(&buf_key);
                }
            } else if !defined_in.is_empty() {
                ui.label(
                    RichText::new(format!("da {defined_in}"))
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
        });
    }

    fn lanes_row(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.add_space(6.0);
        ui.label(RichText::new("lanes — colori delle linee del grafo, separati da virgole").monospace());
        let (raw, defined_in) = self.raw("graph", "lanes");
        let editable = self.draft.is_some();
        let buf_key = ("graph".to_owned(), "lanes".to_owned());
        let buf = self.buffers.entry(buf_key.clone()).or_insert_with(|| raw.clone());
        let edit = ui.add_enabled(
            editable,
            egui::TextEdit::singleline(buf)
                .desired_width(f32::INFINITY)
                .font(egui::TextStyle::Monospace),
        );
        let items: Vec<String> = buf
            .split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        if edit.changed()
            && !items.is_empty()
            && items.iter().all(|i| valid_color_text(i))
            && let Some(d) = &mut self.draft
        {
            d.set_list("graph", "lanes", &items);
        }
        if edit.lost_focus() {
            self.buffers.remove(&buf_key);
        }
        ui.horizontal(|ui| {
            if let Some(p) = &self.preview {
                for &c in &p.graph.lanes {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 3.0, c);
                }
            }
            if defined_in == self.selected && editable {
                if ui.small_button("eredita").clicked()
                    && let Some(d) = &mut self.draft
                {
                    d.unset("graph", "lanes");
                    self.buffers.remove(&buf_key);
                }
            } else if !defined_in.is_empty() {
                ui.label(
                    RichText::new(format!("da {defined_in}"))
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
        });
    }

    fn syntax_row(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(p) = self.preview.clone() else { return };
        ui.horizontal(|ui| {
            ui.add_sized(
                [150.0, 18.0],
                egui::Label::new(RichText::new("syntax_theme").monospace()),
            );
            ui.add_enabled_ui(self.draft.is_some(), |ui| {
                egui::ComboBox::from_id_salt("theme-editor-syntax")
                    .selected_text(&p.diff.syntax_theme)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        let mut names = harmonia_syntax::theme_names();
                        names.sort_by_key(|n| n.to_lowercase());
                        for name in names {
                            if ui.selectable_label(name == p.diff.syntax_theme, &name).clicked()
                                && let Some(d) = &mut self.draft
                            {
                                d.set("diff", "syntax_theme", &name);
                            }
                        }
                    });
            });
            ui.label(
                RichText::new("colori del codice nei diff")
                    .small()
                    .color(theme.ui.text_muted),
            );
        });
    }

    fn text_rows(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(p) = self.preview.clone() else { return };
        let editable = self.draft.is_some();
        let t = &p.typography;
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("theme-editor-text")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Dimensione del testo");
                    let mut size = t.size;
                    if ui
                        .add(
                            egui::Slider::new(&mut size, 10.0..=20.0)
                                .step_by(0.5)
                                .suffix(" pt"),
                        )
                        .changed()
                        && let Some(d) = &mut self.draft
                    {
                        d.set_number("typography", "size", f64::from(size));
                    }
                    ui.end_row();

                    ui.label("Interlinea");
                    let mut lh = t.line_height;
                    if ui
                        .add(egui::Slider::new(&mut lh, 1.0..=2.0).step_by(0.05))
                        .changed()
                        && let Some(d) = &mut self.draft
                    {
                        d.set_number(
                            "typography",
                            "line_height",
                            f64::from((lh * 100.0).round() / 100.0),
                        );
                    }
                    ui.end_row();

                    ui.label("Densità");
                    ui.horizontal(|ui| {
                        for (value, label, key) in [
                            (Density::Compact, "Compatta", "compact"),
                            (Density::Normal, "Normale", "normal"),
                            (Density::Comfortable, "Ariosa", "comfortable"),
                        ] {
                            if ui.selectable_label(t.density == value, label).clicked()
                                && let Some(d) = &mut self.draft
                            {
                                d.set("typography", "density", key);
                            }
                        }
                    });
                    ui.end_row();
                });
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new("I caratteri (font) si scelgono nelle impostazioni di Aspetto.")
                .small()
                .color(theme.ui.text_muted),
        );
    }

    fn contrast(&self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(p) = &self.preview else { return };
        let report = contrast_report(p);
        let failing = report.iter().filter(|c| !c.passes()).count();
        let summary = if failing == 0 {
            "Tutte le coppie rispettano WCAG AA".to_owned()
        } else {
            format!("{failing} coppie sotto la soglia WCAG AA")
        };
        let color = if failing == 0 {
            theme.status.ok
        } else {
            theme.ui.warning
        };
        ui.label(RichText::new(summary).strong().color(color));
        ui.add_space(4.0);
        egui::Grid::new("theme-editor-contrast")
            .striped(true)
            .num_columns(3)
            .show(ui, |ui| {
                let mut rows: Vec<_> = report.iter().collect();
                rows.sort_by(|a, b| a.passes().cmp(&b.passes()).then(a.ratio.total_cmp(&b.ratio)));
                for c in rows {
                    let color = if c.passes() {
                        theme.ui.text
                    } else {
                        theme.ui.warning
                    };
                    ui.label(RichText::new(&c.what).color(color));
                    ui.label(
                        RichText::new(format!("{:.2}:1", c.ratio))
                            .monospace()
                            .color(color),
                    );
                    ui.label(
                        RichText::new(if c.passes() {
                            "ok".to_owned()
                        } else {
                            format!("min {}:1", c.min)
                        })
                        .small()
                        .color(theme.ui.text_muted),
                    );
                    ui.end_row();
                }
            });
    }
}

/// `#hex` valido o riferimento `$nome` (l'esistenza del nome la segnala la diagnostica).
fn valid_color_text(text: &str) -> bool {
    let t = text.trim();
    match t.strip_prefix('$') {
        Some(name) => {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }
        None => parse_hex(t).is_some(),
    }
}
