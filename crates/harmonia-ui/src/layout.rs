//! Layout dei pannelli ricordato per workspace (PLAN.md M5b).
//!
//! egui tiene la dimensione di un pannello in memoria, legata al suo `Id`. Qui l'`Id` include la chiave del
//! layout (il workspace attivo) e la dimensione salvata diventa il `default_size`: cambiando workspace ogni pannello
//! riparte dalla dimensione che aveva lì. Le misure si registrano a ogni frame (confronto di pochi numeri) e l'app
//! le salva su disco solo a mouse rilasciato, mai durante un trascinamento.

use egui::{Context, Id, InnerResponse, Panel};
use harmonia_store::PanelLayout;

/// Chiave del layout fuori da un workspace.
pub const GLOBAL: &str = "global";

#[derive(Debug, Clone, Default)]
struct State {
    key: String,
    layout: PanelLayout,
    dirty: bool,
}

fn state_id() -> Id {
    Id::unique("harmonia-layout")
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<State>(state_id())))
}

/// Attiva il layout di `key`.
pub fn load(ctx: &Context, key: &str, layout: PanelLayout) {
    with(ctx, |s| {
        *s = State {
            key: key.to_owned(),
            layout,
            dirty: false,
        };
    });
}

/// Layout cambiato da salvare: (chiave, layout). Azzera il segnale.
pub fn take_dirty(ctx: &Context) -> Option<(String, PanelLayout)> {
    with(ctx, |s| {
        std::mem::take(&mut s.dirty).then(|| (s.key.clone(), s.layout.clone()))
    })
}

pub fn size(ctx: &Context, name: &str) -> Option<f32> {
    with(ctx, |s| s.layout.sizes.get(name).copied())
}

/// Registra una dimensione (ignora variazioni sotto il mezzo punto).
pub fn remember(ctx: &Context, name: &str, value: f32) {
    if !value.is_finite() || value <= 0.0 {
        return;
    }
    with(ctx, |s| {
        let old = s.layout.sizes.get(name).copied();
        if old.is_none_or(|o| (o - value).abs() >= 0.5) {
            s.layout.sizes.insert(name.to_owned(), value.round());
            s.dirty = true;
        }
    });
}

/// Salt per gli `Id` di pannelli e tabelle: cambia con il workspace.
pub fn salt(ctx: &Context, name: &str) -> (String, String) {
    (name.to_owned(), with(ctx, |s| s.key.clone()))
}

pub fn hidden(ctx: &Context, column: &str) -> bool {
    with(ctx, |s| s.layout.hidden_columns.iter().any(|c| c == column))
}

pub fn set_hidden(ctx: &Context, column: &str, hide: bool) {
    with(ctx, |s| {
        let cols = &mut s.layout.hidden_columns;
        let present = cols.iter().any(|c| c == column);
        if hide && !present {
            cols.push(column.to_owned());
        } else if !hide && present {
            cols.retain(|c| c != column);
        } else {
            return;
        }
        s.dirty = true;
    });
}

/// Pannello sinistro con larghezza ricordata (registrarla con [`remember_width`] sulla risposta).
pub fn left(ctx: &Context, name: &str, default: f32) -> Panel {
    Panel::left(salt(ctx, name)).default_size(size(ctx, name).unwrap_or(default))
}

/// Pannello superiore con altezza ricordata (registrarla con [`remember_height`] sulla risposta).
pub fn top(ctx: &Context, name: &str, default: f32) -> Panel {
    Panel::top(salt(ctx, name)).default_size(size(ctx, name).unwrap_or(default))
}

/// Pannello inferiore con altezza ricordata (registrarla con [`remember_height`] sulla risposta).
pub fn bottom(ctx: &Context, name: &str, default: f32) -> Panel {
    Panel::bottom(salt(ctx, name)).default_size(size(ctx, name).unwrap_or(default))
}

pub fn remember_width<R>(ctx: &Context, name: &str, response: &InnerResponse<R>) {
    remember(ctx, name, response.response.rect.width());
}

pub fn remember_height<R>(ctx: &Context, name: &str, response: &InnerResponse<R>) {
    remember(ctx, name, response.response.rect.height());
}
