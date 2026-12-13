//! Notifiche brevi in basso a destra: esito delle operazioni su un solo repo (fetch, pull, push, clone).
//!
//! Spariscono da sole dopo qualche secondo (il passaggio del mouse le trattiene) o con un clic. Non tengono
//! acceso il ridisegno continuo: chiedono un solo repaint per la scadenza più vicina.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Align2, RichText};
use harmonia_theme::Theme;

use crate::icons::Icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Success,
    Warning,
    Error,
}

#[derive(Debug)]
struct Toast {
    id: u64,
    kind: Kind,
    title: String,
    detail: String,
    /// Repository che un clic apre; senza, il clic chiude la notifica.
    open: Option<PathBuf>,
    /// Istante da cui conta la durata (si sposta in avanti mentre il mouse è sopra).
    since: Instant,
}

#[derive(Debug, Default)]
pub struct Toasts {
    items: Vec<Toast>,
    next_id: u64,
}

impl Toasts {
    const LIFE: Duration = Duration::from_secs(5);
    /// Gli errori e le notifiche da cliccare restano di più: c'è da leggere, o da decidere.
    const LIFE_ERROR: Duration = Duration::from_secs(10);
    const MAX: usize = 4;
    const WIDTH: f32 = 360.0;

    pub fn push(&mut self, kind: Kind, title: impl Into<String>, detail: impl Into<String>) {
        self.add(kind, title.into(), detail.into(), None);
    }

    /// Esito positivo con un repository da aprire con un clic.
    pub fn push_open(&mut self, title: impl Into<String>, detail: impl Into<String>, repo: PathBuf) {
        self.add(Kind::Success, title.into(), detail.into(), Some(repo));
    }

    fn add(&mut self, kind: Kind, title: String, detail: String, open: Option<PathBuf>) {
        // La notifica sparisce dopo pochi secondi: il log ne conserva traccia per le segnalazioni.
        // Il dettaglio può riportare lo stderr di git: le credenziali negli URL non vanno scritte su disco.
        match kind {
            Kind::Success => {}
            Kind::Warning => {
                tracing::warn!(%title, detail = %harmonia_git::redact_credentials(&detail), "notifica");
            }
            Kind::Error => {
                tracing::error!(%title, detail = %harmonia_git::redact_credentials(&detail), "notifica");
            }
        }
        self.items.push(Toast {
            id: self.next_id,
            kind,
            title,
            detail,
            open,
            since: Instant::now(),
        });
        self.next_id += 1;
        if self.items.len() > Self::MAX {
            self.items.remove(0);
        }
    }

    fn life(toast: &Toast) -> Duration {
        if toast.kind == Kind::Error || toast.open.is_some() {
            Self::LIFE_ERROR
        } else {
            Self::LIFE
        }
    }

    /// Disegna le notifiche sopra `area` (l'area centrale), ancorate al suo angolo in basso a destra. Restituisce il
    /// repository da aprire, se si è cliccata una notifica che ne propone uno.
    pub fn show(&mut self, ctx: &egui::Context, theme: &Theme, area: egui::Rect) -> Option<PathBuf> {
        let now = Instant::now();
        self.items.retain(|t| now.duration_since(t.since) < Self::life(t));
        if self.items.is_empty() {
            return None;
        }
        let tokens = &theme.ui;
        let mut open = None;
        let mut dismissed = Vec::new();
        let mut hovered = Vec::new();
        let base = egui::Id::unique("toasts");
        egui::Area::new(base)
            .order(egui::Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(area.right_bottom() - egui::vec2(12.0, 12.0))
            .show(ctx, |ui| {
                ui.set_max_width(Self::WIDTH);
                ui.spacing_mut().item_spacing.y = 8.0;
                for toast in &self.items {
                    let (icon, color) = match toast.kind {
                        Kind::Success => (Icon::Success, theme.status.ok),
                        Kind::Warning => (Icon::Conflict, tokens.warning),
                        Kind::Error => (Icon::Failure, tokens.error),
                    };
                    let frame = egui::Frame::popup(ui.style())
                        .fill(tokens.surface_bg)
                        .stroke(egui::Stroke::new(1.0, tokens.border))
                        .inner_margin(egui::Margin::symmetric(12, 10));
                    let response = frame
                        .show(ui, |ui| {
                            ui.set_width(Self::WIDTH);
                            ui.horizontal_top(|ui| {
                                if icon.is_shown() {
                                    ui.label(icon.rich().color(color).size(theme.typography.size * 1.25));
                                }
                                ui.vertical(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&toast.title).strong().color(tokens.text_strong),
                                        )
                                        .wrap(),
                                    );
                                    if !toast.detail.is_empty() {
                                        ui.add(
                                            egui::Label::new(RichText::new(&toast.detail).color(tokens.text))
                                                .wrap(),
                                        );
                                    }
                                });
                            });
                        })
                        .response;
                    // Striscia colorata a sinistra: l'esito si legge anche senza icone.
                    let r = response.rect;
                    let cr = frame.corner_radius;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(r.left_top(), egui::pos2(r.left() + 3.0, r.bottom())),
                        egui::CornerRadius {
                            nw: cr.nw,
                            sw: cr.sw,
                            ne: 0,
                            se: 0,
                        },
                        color,
                    );
                    let response = ui.interact(r, base.with(toast.id), egui::Sense::click());
                    if response.clicked() {
                        open.clone_from(&toast.open);
                        dismissed.push(toast.id);
                    } else if response.hovered() {
                        hovered.push(toast.id);
                    }
                }
            });
        self.items.retain(|t| !dismissed.contains(&t.id));
        for t in &mut self.items {
            if hovered.contains(&t.id) {
                t.since = now;
            }
        }
        // Un solo repaint, alla prossima scadenza.
        if let Some(left) = self
            .items
            .iter()
            .map(|t| Self::life(t).saturating_sub(now.duration_since(t.since)))
            .min()
        {
            ctx.request_repaint_after(left);
        }
        open
    }
}
