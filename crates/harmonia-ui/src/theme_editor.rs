//! Editor di temi in-app (PLAN.md M5b): anteprima live su tutta l'app, duplica / importa / esporta / elimina,
//! controllo del contrasto WCAG.
//!
//! I temi integrati non si modificano: si duplicano. Una bozza contiene solo ciò che si sovrascrive; il resto si
//! eredita (`extends`). Le modifiche si vedono subito su tutta l'interfaccia ma arrivano su disco solo con
//! "Salva"; chiudendo senza salvare si torna al tema attivo.

use harmonia_i18n::tr;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Color32, RichText};
use harmonia_theme::edit::{ThemeDraft, contrast_report, to_hex, token_color};
use harmonia_theme::{
    Density, Diagnostic, DiffColors, RefTokens, ShapeTokens, StatusTokens, Theme, ThemeKind, ThemeSet,
    UiTokens, parse_hex,
};

use crate::text_menu::TextMenuExt;
use crate::theme_preview;

/// Larghezza della colonna di anteprima.
const PREVIEW_W: f32 = 300.0;
/// Larghezza minima dell'editor accanto all'anteprima; sotto, l'anteprima va sotto l'editor.
const EDITOR_MIN_W: f32 = 360.0;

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
    fonts_dir: PathBuf,
    font_list: Option<Vec<String>>,
    /// Font personali scelti nelle impostazioni di Aspetto: coprono quelli del tema.
    fonts_overridden: bool,
    /// Densità personale scelta nelle impostazioni di Aspetto: copre quella del tema.
    density_overridden: bool,
    selected: String,
    /// Tema scelto prima di duplicare o importare: annullando la bozza nuova si torna lì.
    previous: String,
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
    /// Chiusura chiesta con modifiche non salvate: si chiede conferma.
    confirm_close: bool,
    message: Option<(bool, String)>,
}

impl ThemeEditor {
    /// Si apre sul tema attivo per la modalità corrente.
    pub fn new(themes_dir: PathBuf, fonts_dir: PathBuf, set: &ThemeSet, active: &str) -> Self {
        let mut editor = Self {
            themes_dir,
            fonts_dir,
            font_list: None,
            fonts_overridden: false,
            density_overridden: false,
            selected: String::new(),
            previous: String::new(),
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
            confirm_close: false,
            message: None,
        };
        editor.select(set, active);
        editor
    }

    pub fn set_fonts_overridden(&mut self, overridden: bool) {
        self.fonts_overridden = overridden;
    }

    pub fn set_density_overridden(&mut self, overridden: bool) {
        self.density_overridden = overridden;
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

    fn window_id() -> egui::Id {
        egui::Id::unique("theme-editor-window")
    }

    /// Porta davanti la finestra, se è coperta da un'altra.
    pub fn bring_to_front(ctx: &egui::Context) {
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, Self::window_id()));
    }

    pub fn dirty(&self) -> bool {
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

    /// Anteprima del tema e avvisi della risoluzione.
    fn preview_column(&self, ui: &mut egui::Ui, theme: &Theme) {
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
    }

    /// Una frame della finestra. `set` è l'insieme di temi caricato dall'app.
    pub fn show(&mut self, ctx: &egui::Context, set: &ThemeSet, theme: &Theme) -> Option<EditorEvent> {
        let mut open = true;
        let mut event = None;
        egui::Window::new(tr().te_title())
            .id(Self::window_id())
            .open(&mut open)
            .default_size([900.0, 640.0])
            .max_width(ctx.content_rect().width() - 40.0)
            .max_height(ctx.content_rect().height() - 40.0)
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| event = self.contents(ui, set, theme));
        if !open && self.dirty() {
            self.confirm_close = true;
            open = true;
        }
        if self.confirm_close && self.confirm_close_dialog(ctx) {
            open = false;
        }
        if !open {
            self.preview = None;
            return Some(EditorEvent::Closed);
        }
        event
    }

    /// Conferma della chiusura con modifiche non salvate. `true` se va chiuso.
    fn confirm_close_dialog(&mut self, ctx: &egui::Context) -> bool {
        let mut discard = false;
        let modal = egui::Modal::new(egui::Id::unique("theme-editor-close")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(tr().confirm());
            ui.label(tr().te_unsaved());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr().te_close_without_saving()).clicked() {
                    discard = true;
                }
                if ui.button(tr().back()).clicked() {
                    self.confirm_close = false;
                }
            });
        });
        if modal.should_close() {
            self.confirm_close = false;
        }
        discard
    }

    fn contents(&mut self, ui: &mut egui::Ui, set: &ThemeSet, theme: &Theme) -> Option<EditorEvent> {
        let muted = theme.ui.text_muted;
        let before = self.draft.clone();
        let message_before = self.message.clone();
        let mut event = None;

        // --- Scelta del tema e azioni ---
        ui.horizontal(|ui| {
            ui.label(tr().te_theme());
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
                                tr().te_builtin(&s.name)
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
            .on_disabled_hover_text(tr().te_save_or_cancel_first());
            if let Some(id) = chosen {
                self.select(set, &id);
                event = Some(EditorEvent::PreviewChanged);
            }
            let dirty = self.dirty();
            if ui
                .add_enabled(!dirty, egui::Button::new(tr().te_duplicate()))
                .on_hover_text(tr().te_duplicate_hint())
                .on_disabled_hover_text(tr().te_save_or_cancel())
                .clicked()
            {
                let name = tr().te_copy_of(
                    set.get(&self.selected)
                        .map_or(tr().te_theme(), |s| s.name.as_str()),
                );
                let draft = ThemeDraft::duplicate(set, &self.selected, &name);
                self.previous = std::mem::replace(&mut self.selected, draft.id.clone());
                self.draft = Some(draft);
                self.saved = None; // mai salvato
                self.buffers.clear();
                self.message = Some((true, tr().te_duplicated().into()));
            }
            if ui
                .button(tr().te_import_menu())
                .on_hover_text(tr().te_import_hint())
                .clicked()
            {
                self.show_import = !self.show_import;
            }
            let toml = self.draft.as_ref().map(ThemeDraft::to_toml);
            if ui
                .add_enabled(toml.is_some(), egui::Button::new(tr().te_export()))
                .on_hover_text(tr().te_export_hint())
                .on_disabled_hover_text(tr().te_export_builtin())
                .clicked()
                && let Some(text) = toml
            {
                ui.ctx().copy_text(text);
                self.message = Some((true, tr().te_copied().into()));
            }
            if ui.button(tr().open_themes_folder()).clicked() {
                crate::open_in_file_manager(&self.themes_dir);
            }
        });

        if self.show_import {
            ui.group(|ui| {
                ui.label(RichText::new(tr().te_paste_here()).small().color(muted));
                ui.add(
                    egui::TextEdit::multiline(&mut self.import_text)
                        .code_editor()
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                )
                .text_menu();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.dirty(), egui::Button::new(tr().te_import()))
                        .on_disabled_hover_text(tr().te_save_or_cancel())
                        .clicked()
                    {
                        match ThemeDraft::import(set, &self.import_text) {
                            Ok(draft) => {
                                self.previous = std::mem::replace(&mut self.selected, draft.id.clone());
                                self.draft = Some(draft);
                                self.saved = None;
                                self.buffers.clear();
                                self.show_import = false;
                                self.import_text.clear();
                                self.message = Some((true, tr().te_imported().into()));
                            }
                            Err(e) => self.message = Some((false, tr().te_import_failed(e))),
                        }
                    }
                    if ui.button(tr().report_close()).clicked() {
                        self.show_import = false;
                    }
                });
            });
        }

        // --- Nome e stato ---
        let is_new = self.saved.is_none() && self.draft.is_some();
        ui.horizontal(|ui| match &mut self.draft {
            None => {
                ui.label(RichText::new(tr().te_builtin_readonly()).color(muted));
            }
            Some(draft) => {
                ui.label(tr().te_name());
                let mut name = draft.name().to_owned();
                if ui
                    .add(egui::TextEdit::singleline(&mut name).desired_width(220.0))
                    .text_menu()
                    .changed()
                {
                    draft.set_name(&name);
                }
                ui.label(RichText::new(tr().te_file(&draft.id)).small().color(muted));
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Palette, "Palette"),
                (Tab::Ui, tr().te_tab_ui()),
                (Tab::StatusRefs, tr().te_tab_status_refs()),
                (Tab::Diff, "Diff"),
                (Tab::Graph, tr().te_tab_graph()),
                (Tab::Text, tr().te_tab_text()),
                (Tab::Contrast, tr().te_tab_contrast()),
            ] {
                ui.selectable_value(&mut self.tab, tab, label);
            }
        });
        ui.separator();

        let footer_h = 40.0;
        let body_h = (ui.available_height() - footer_h).clamp(160.0, 560.0);
        let top_down = egui::Layout::top_down(egui::Align::Min);
        if ui.available_width() < EDITOR_MIN_W + PREVIEW_W + 16.0 {
            // Finestra stretta (schermo piccolo o zoom alto): l'anteprima va sotto l'editor invece che accanto.
            let editor_h = (body_h * 0.6).round();
            let width = ui.available_width();
            ui.allocate_ui_with_layout(egui::vec2(width, editor_h), top_down, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("theme-editor-body")
                    .show(ui, |ui| {
                        ui.set_min_width(width - 16.0);
                        self.tab_contents(ui, theme);
                    });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("theme-editor-preview")
                .max_height(body_h - editor_h)
                .show(ui, |ui| {
                    ui.set_max_width(PREVIEW_W.min(width));
                    self.preview_column(ui, theme);
                });
        } else {
            ui.horizontal_top(|ui| {
                let editor_w = ui.available_width() - PREVIEW_W - 16.0;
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
                    self.preview_column(ui, theme);
                });
            });
        }

        // --- Salvataggio ---
        ui.separator();
        ui.horizontal(|ui| {
            let can_save = self.draft.is_some() && (self.dirty() || is_new);
            if ui
                .add_enabled(can_save, egui::Button::new(tr().te_save_and_use()))
                .clicked()
                && let Some(draft) = &self.draft
            {
                match draft.save(&self.themes_dir) {
                    Ok(path) => {
                        self.saved = self.draft.clone();
                        let kind = self.preview.as_ref().map_or(ThemeKind::Dark, |t| t.kind);
                        self.message = Some((true, tr().te_saved_in(path.display())));
                        event = Some(EditorEvent::Saved {
                            id: draft.id.clone(),
                            kind,
                        });
                    }
                    Err(e) => self.message = Some((false, tr().te_save_failed(e))),
                }
            }
            if ui
                .add_enabled(self.dirty(), egui::Button::new(tr().te_discard_changes()))
                .clicked()
            {
                if is_new {
                    let previous = std::mem::take(&mut self.previous);
                    self.select(set, &previous);
                } else {
                    self.draft = self.saved.clone();
                    self.buffers.clear();
                }
            }
            let deletable = self.draft.is_some() && !is_new;
            if deletable {
                let label = if self.confirm_delete {
                    tr().te_confirm_delete()
                } else {
                    tr().te_delete()
                };
                if ui.button(RichText::new(label).color(theme.ui.error)).clicked() {
                    if self.confirm_delete {
                        let id = self.selected.clone();
                        let path = self.themes_dir.join(format!("{id}.toml"));
                        match std::fs::remove_file(&path) {
                            Ok(()) => event = Some(EditorEvent::Deleted(id)),
                            Err(e) => self.message = Some((false, tr().te_delete_failed(e))),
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
            // Il messaggio precedente è superato, non quello appena scritto (duplicato, importato).
            if self.message == message_before {
                self.message = None;
            }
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
                    RichText::new(tr().te_palette_help())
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
            // Finché non è un colore valido la modifica non entra nel tema: lo si vede mentre si scrive.
            let invalid = editable && !valid_color_text(buf);
            let edit = ui
                .add_enabled(
                    editable,
                    egui::TextEdit::singleline(buf)
                        .desired_width(150.0)
                        .font(egui::TextStyle::Monospace)
                        .text_color_opt(invalid.then_some(theme.ui.error)),
                )
                .text_menu();
            let edit = if invalid {
                edit.on_hover_text(tr().te_invalid_color())
            } else {
                edit
            };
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
                    .small_button(tr().te_inherit())
                    .on_hover_text(tr().te_inherit_hint())
                    .clicked()
                    && let Some(d) = &mut self.draft
                {
                    d.unset(section, key);
                    self.buffers.remove(&buf_key);
                }
            } else if !defined_in.is_empty() {
                ui.label(
                    RichText::new(tr().te_from(defined_in))
                        .small()
                        .color(theme.ui.text_muted),
                );
            }
        });
    }

    fn lanes_row(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        ui.add_space(6.0);
        ui.label(RichText::new(tr().te_lanes_help()).monospace());
        let (raw, defined_in) = self.raw("graph", "lanes");
        let editable = self.draft.is_some();
        let buf_key = ("graph".to_owned(), "lanes".to_owned());
        let buf = self.buffers.entry(buf_key.clone()).or_insert_with(|| raw.clone());
        let edit = ui
            .add_enabled(
                editable,
                egui::TextEdit::singleline(buf)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            )
            .text_menu();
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
                    ui.painter().rect_filled(rect, theme.shape.radius, c);
                }
            }
            if defined_in == self.selected && editable {
                if ui.small_button(tr().te_inherit()).clicked()
                    && let Some(d) = &mut self.draft
                {
                    d.unset("graph", "lanes");
                    self.buffers.remove(&buf_key);
                }
            } else if !defined_in.is_empty() {
                ui.label(
                    RichText::new(tr().te_from(defined_in))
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
                RichText::new(tr().te_syntax_help())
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
                    let fonts_dir = &self.fonts_dir;
                    let fonts = self
                        .font_list
                        .get_or_insert_with(|| crate::fonts::list(fonts_dir));
                    for (label, key, current) in [
                        (tr().font_text(), "ui_font", &t.ui_font),
                        (tr().font_code(), "mono_font", &t.mono_font),
                    ] {
                        ui.label(label);
                        let mut chosen = current.clone();
                        let shown = if chosen == "default" {
                            tr().te_font_default()
                        } else {
                            chosen.as_str()
                        };
                        egui::ComboBox::from_id_salt(("theme-editor-font", key))
                            .selected_text(shown.to_owned())
                            .width(220.0)
                            .show_ui(ui, |ui| {
                                // Menu appena aperto: si vedono anche i font aggiunti nel frattempo alla cartella.
                                if crate::layout::appeared(ui.ctx(), ui.scope_id()) {
                                    *fonts = crate::fonts::list(fonts_dir);
                                }
                                ui.selectable_value(
                                    &mut chosen,
                                    "default".to_owned(),
                                    tr().te_font_default(),
                                );
                                for f in fonts.iter() {
                                    ui.selectable_value(&mut chosen, f.clone(), f);
                                }
                            });
                        if chosen != *current
                            && let Some(d) = &mut self.draft
                        {
                            d.set("typography", key, &chosen);
                        }
                        ui.end_row();
                    }

                    ui.label(tr().te_text_size());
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

                    ui.label(tr().te_line_height());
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

                    ui.label(tr().te_density());
                    ui.horizontal(|ui| {
                        for (value, label, key) in [
                            (Density::Compact, tr().density_compact(), "compact"),
                            (Density::Normal, tr().density_normal(), "normal"),
                            (Density::Comfortable, tr().density_comfortable(), "comfortable"),
                        ] {
                            if ui.selectable_label(t.density == value, label).clicked()
                                && let Some(d) = &mut self.draft
                            {
                                d.set("typography", "density", key);
                            }
                        }
                    });
                    ui.end_row();

                    for (label, key, current) in [
                        (tr().te_control_radius(), "control_radius", p.shape.control_radius),
                        (tr().te_radius(), "radius", p.shape.radius),
                        (tr().te_window_radius(), "window_radius", p.shape.window_radius),
                    ] {
                        ui.label(label);
                        let mut radius = current;
                        let (min, max) = ShapeTokens::RANGE;
                        if ui
                            .add(
                                egui::Slider::new(&mut radius, min..=max)
                                    .step_by(1.0)
                                    .suffix(" pt"),
                            )
                            .changed()
                            && let Some(d) = &mut self.draft
                        {
                            d.set_number(ShapeTokens::SECTION, key, f64::from(radius));
                        }
                        ui.end_row();
                    }
                });
        });
        if self.fonts_overridden {
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr().te_fonts_note())
                    .small()
                    .color(theme.ui.warning),
            );
        }
        if self.density_overridden {
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr().te_density_note())
                    .small()
                    .color(theme.ui.warning),
            );
        }
    }

    fn contrast(&self, ui: &mut egui::Ui, theme: &Theme) {
        let Some(p) = &self.preview else { return };
        let report = contrast_report(p);
        let failing = report.iter().filter(|c| !c.passes()).count();
        let summary = if failing == 0 {
            tr().te_all_pass().to_owned()
        } else {
            tr().te_failing_pairs(failing)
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
