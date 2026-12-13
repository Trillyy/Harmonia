//! Layout dei pannelli ricordato per workspace (PLAN.md M5b).
//!
//! egui tiene la dimensione di un pannello in memoria, legata al suo `Id`. Qui l'`Id` include la chiave del
//! layout (il workspace attivo) e la dimensione salvata diventa il `default_size`: cambiando workspace ogni pannello
//! riparte dalla dimensione che aveva lì. Le misure di un pannello si registrano mentre l'utente ne trascina il
//! bordo (confronto di pochi numeri) e l'app le salva su disco solo a mouse rilasciato, mai durante un
//! trascinamento. Fuori dal trascinamento il pannello riparte a ogni frame dalla misura ricordata, limitata al suo
//! intervallo: nelle finestre strette si restringe senza perdere la misura scelta.

use egui::containers::panel::PanelState;
use egui::{Context, Id, InnerResponse, Panel, Ui};
use harmonia_store::PanelLayout;
use harmonia_theme::Theme;

/// Chiave del layout fuori da un workspace.
pub const GLOBAL: &str = "global";

#[derive(Debug, Clone, Default)]
struct State {
    key: String,
    layout: PanelLayout,
    dirty: bool,
    /// Pannello di cui l'utente sta trascinando il bordo.
    resizing: Option<String>,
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
            resizing: None,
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
pub fn left(ui: &Ui, name: &str, default: f32) -> Panel {
    Panel::left(follow_remembered(ui, name)).default_size(size(ui.ctx(), name).unwrap_or(default))
}

/// Pannello sinistro ridimensionabile con larghezza ricordata, al massimo metà dello spazio e mai oltre `max`.
pub fn side_panel(
    ui: &mut Ui,
    theme: &Theme,
    name: &str,
    default: f32,
    max: f32,
    margin: i8,
    content: impl FnOnce(&mut Ui),
) {
    let panel = left(ui, name, default)
        .resizable(true)
        .size_range(side_range(ui.available_width(), 200.0, max, 0.5))
        .frame(
            egui::Frame::new()
                .fill(theme.ui.panel_bg)
                .inner_margin(egui::Margin::same(margin)),
        )
        .show(ui, content);
    remember_width(ui.ctx(), name, &panel);
}

/// Pannello superiore con altezza ricordata (registrarla con [`remember_height`] sulla risposta).
pub fn top(ui: &Ui, name: &str, default: f32) -> Panel {
    Panel::top(follow_remembered(ui, name)).default_size(size(ui.ctx(), name).unwrap_or(default))
}

/// Pannello inferiore con altezza ricordata (registrarla con [`remember_height`] sulla risposta).
pub fn bottom(ui: &Ui, name: &str, default: f32) -> Panel {
    Panel::bottom(follow_remembered(ui, name)).default_size(size(ui.ctx(), name).unwrap_or(default))
}

/// Salt del pannello `name`. Fuori da un trascinamento dimentica la misura che egui conserva dall'ultimo frame,
/// così il pannello riparte ogni volta dalla dimensione ricordata, limitata al suo intervallo: stretto da una
/// finestra piccola (o da uno zoom alto), torna com'era appena c'è di nuovo spazio.
fn follow_remembered(ui: &Ui, name: &str) -> (String, String) {
    let salt = salt(ui.ctx(), name);
    let id = ui.scope_id().with(&salt);
    // Stesso `Id` che egui dà alla maniglia di ridimensionamento del pannello.
    let dragging = ui.ctx().is_being_dragged(id.with("__resize"));
    with(ui.ctx(), |s| {
        if dragging {
            s.resizing = Some(name.to_owned());
        } else if s.resizing.as_deref() == Some(name) {
            s.resizing = None;
        }
    });
    if !dragging {
        ui.data_mut(|d| d.remove::<PanelState>(id));
    }
    salt
}

fn resizing(ctx: &Context, name: &str) -> bool {
    with(ctx, |s| s.resizing.as_deref() == Some(name))
}

/// Intervallo di larghezza di un pannello laterale dentro uno spazio largo `available`: al massimo `share` dello
/// spazio (e mai oltre `max`), così nelle finestre strette e con lo zoom alto il contenuto accanto resta usabile.
/// Il pannello si restringe da solo con la finestra e torna alla larghezza ricordata quando c'è di nuovo spazio.
pub fn side_range(available: f32, min: f32, max: f32, share: f32) -> std::ops::RangeInclusive<f32> {
    let cap = (available * share).clamp(min, max);
    min..=cap
}

/// Registra la larghezza di un pannello, solo mentre l'utente ne trascina il bordo: un pannello ristretto dalla
/// finestra non deve cambiare la misura scelta.
pub fn remember_width<R>(ctx: &Context, name: &str, response: &InnerResponse<R>) {
    if resizing(ctx, name) {
        remember(ctx, name, response.response.rect.width());
    }
}

/// Come [`remember_width`], per l'altezza.
pub fn remember_height<R>(ctx: &Context, name: &str, response: &InnerResponse<R>) {
    if resizing(ctx, name) {
        remember(ctx, name, response.response.rect.height());
    }
}

/// Colonna di una tabella da adattare alla larghezza disponibile ([`fit_columns`]).
#[derive(Debug, Clone, Copy)]
pub struct FitColumn {
    /// Larghezza scelta (ricordata o iniziale).
    pub want: f32,
    /// Larghezza sotto cui la colonna non è più leggibile: piuttosto si nasconde.
    pub floor: f32,
    /// Le colonne con priorità più bassa si nascondono per prime.
    pub priority: u8,
}

/// Adatta le colonne a `budget` punti, per le finestre strette e lo zoom alto: se le larghezze scelte non ci
/// stanno, le stringe in proporzione fino al loro minimo; se neanche i minimi ci stanno, nasconde le colonne meno
/// importanti. La colonna con priorità più alta resta sempre. Restituisce per ogni colonna la larghezza da usare
/// (`None`: nascosta). Le larghezze ricordate non cambiano: allargando la finestra le colonne tornano come prima.
pub fn fit_columns(cols: &[FitColumn], budget: f32) -> Vec<Option<f32>> {
    let floor = |c: &FitColumn| c.floor.min(c.want);
    let mut keep = vec![true; cols.len()];
    loop {
        let kept: Vec<usize> = (0..cols.len()).filter(|&i| keep[i]).collect();
        if kept.len() <= 1 || kept.iter().map(|&i| floor(&cols[i])).sum::<f32>() <= budget {
            break;
        }
        if let Some(&i) = kept.iter().min_by_key(|&&i| cols[i].priority) {
            keep[i] = false;
        }
    }
    let kept = cols.iter().zip(&keep).filter(|(_, k)| **k).map(|(c, _)| c);
    let want: f32 = kept.clone().map(|c| c.want).sum();
    let slack: f32 = kept.map(|c| c.want - floor(c)).sum();
    // Quanto togliere a ogni colonna, in proporzione al margine che ha sopra il suo minimo.
    let shrink = if want <= budget || slack <= 0.0 {
        0.0
    } else {
        ((want - budget) / slack).min(1.0)
    };
    cols.iter()
        .zip(&keep)
        .map(|(c, &k)| k.then(|| (c.want - (c.want - floor(c)) * shrink).round()))
        .collect()
}

/// Riga con un'intestazione a sinistra e dei pulsanti allineati a destra. Se i pulsanti non ci stanno accanto
/// all'intestazione (pannello stretto, zoom alto) vanno a capo, sempre a destra, invece di coprirla. Per saperlo
/// si usa la loro larghezza misurata al frame precedente (un numero in memoria per riga).
pub fn header_row(ui: &mut Ui, id_salt: &str, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with(("header_row", id_salt));
    let needed: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
    let mut right = Some(right);
    let trailing = |ui: &mut Ui, right: Box<dyn FnOnce(&mut Ui) + '_>| {
        // Alta una riga: a capo, in un `Ui` verticale, `with_layout` prenderebbe tutta l'altezza rimasta.
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        let width = ui
            .allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                right(ui);
                ui.min_rect().width()
            })
            .inner;
        ui.data_mut(|d| d.insert_temp(id, width));
    };
    ui.horizontal(|ui| {
        left(ui);
        if ui.available_width() >= needed + ui.spacing().item_spacing.x
            && let Some(right) = right.take()
        {
            trailing(ui, Box::new(right));
        }
    });
    if let Some(right) = right {
        trailing(ui, Box::new(right));
    }
}

/// Riga che va a capo quando gli elementi non ci stanno (finestra stretta, zoom alto) invece di uscire dal bordo.
/// I testi dei pulsanti non si spezzano: passa a capo l'elemento intero.
pub fn wrapped<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        add(ui)
    })
    .inner
}

/// Come [`wrapped`], rientrata dai bordi: per le intestazioni nei pannelli senza margine interno (i diff).
pub fn wrapped_header<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(8, 0))
        .show(ui, |ui| wrapped(ui, add))
        .inner
}

/// Altezza delle righe di una lista di pulsanti selezionabili: il testo con i margini del pulsante può superare
/// `interact_size.y`, e righe più alte di quanto si dice a `show_rows` sfalsano lo scorrimento.
pub fn button_row_height(ui: &Ui) -> f32 {
    let text = ui
        .text_style_height(&egui::TextStyle::Body)
        .max(ui.text_style_height(&egui::TextStyle::Monospace));
    (text + 2.0 * ui.spacing().button_padding.y)
        .max(ui.spacing().interact_size.y)
        .ceil()
}

/// Testo tagliato con «…» per lasciare `reserve` punti a ciò che segue sulla stessa riga (contatori, pulsanti).
pub fn truncated_label(ui: &mut Ui, text: egui::RichText, reserve: f32) {
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - reserve).max(60.0));
        ui.add(egui::Label::new(text).truncate());
    });
}

/// Scrive col `painter` un testo su una riga, centrato in verticale su `left_center` e tagliato con «…» a `max_width`.
/// Come [`egui::Painter::text`] usa la cache dei testi di egui: si può chiamare a ogni frame.
pub fn elided_text(
    painter: &egui::Painter,
    left_center: egui::Pos2,
    max_width: f32,
    text: impl Into<String>,
    font: egui::FontId,
    color: egui::Color32,
) {
    let galley = elided_galley(painter, max_width, text, font, color);
    let pos = egui::pos2(left_center.x, left_center.y - galley.size().y / 2.0);
    painter.galley(pos, galley, color);
}

/// Testo su una riga, tagliato con «…» se supera `max_width`.
pub fn elided_galley(
    painter: &egui::Painter,
    max_width: f32,
    text: impl Into<String>,
    font: egui::FontId,
    color: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(0.0));
    painter.layout_job(job)
}

/// Altezza di una lista dentro una finestra modale: quella voluta, ridotta perché la finestra stia nell'area visibile
/// con sotto ancora `footer` punti di contenuto. Va chiamata subito prima della lista.
pub fn modal_list_height(ui: &Ui, want: f32, footer: f32) -> f32 {
    // Margini della finestra e un po' d'aria attorno.
    const CHROME: f32 = 48.0;
    let room = ui.ctx().content_rect().height() - CHROME - ui.min_rect().height() - footer;
    room.clamp(80.0, want.max(80.0))
}

/// `true` al primo frame in cui `id` compare (menu o campo che nel frame precedente non c'era).
pub fn appeared(ctx: &Context, id: Id) -> bool {
    let frame = ctx.cumulative_frame_nr();
    let slot = id.with("appeared");
    let previous = ctx.data_mut(|d| {
        let previous = d.get_temp::<u64>(slot);
        d.insert_temp(slot, frame);
        previous
    });
    previous.is_none_or(|p| p + 1 < frame)
}
