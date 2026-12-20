//! Anteprima dei file che non sono testo (immagini, PDF, font, audio): le versioni prima e dopo una modifica, affiancate.
//!
//! Lettura e decodifica avvengono in background e solo per il file mostrato, uno alla volta: scorrendo in fretta un
//! elenco non si accumulano lavori. In memoria restano solo le due versioni mostrate.

mod audio;
mod font;
mod pdf;
mod picture;

use egui::{RichText, Sense, TextureHandle, TextureOptions, vec2};
use harmonia_core::diff::FileBytes;
use harmonia_core::repo::GitPath;
use harmonia_git::GitError;
use harmonia_i18n::tr;
use harmonia_theme::Theme;

use crate::detail_view::pane_note;
use crate::icons::Icon;
use crate::task::Task;
use crate::widgets::small_label;

/// Oltre questa dimensione il file non si legge.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Lato massimo, in pixel, di ciò che si passa alla scheda grafica: di più bloccherebbe un frame.
const MAX_SIDE: u32 = 1536;
/// Lato dei quadretti dietro alle parti trasparenti.
const CHECKER: f32 = 12.0;

/// Tipo di file di cui si può mostrare l'anteprima.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Image(image::ImageFormat),
    Pdf,
    Font,
    Audio(lofty::file::FileType),
}

impl Kind {
    /// Tipo di `path` secondo l'estensione; `None` se non se ne può mostrare l'anteprima.
    pub fn of(path: &GitPath) -> Option<Self> {
        let name = path.file_name();
        let extension = name.rsplit_once('.')?.1.to_lowercase();
        match extension.as_str() {
            "pdf" => Some(Self::Pdf),
            "ttf" | "otf" | "ttc" | "otc" => Some(Self::Font),
            e => image::ImageFormat::from_extension(e)
                .filter(image::ImageFormat::reading_enabled)
                .map(Self::Image)
                .or_else(|| audio::format_of(e).map(Self::Audio)),
        }
    }

    /// L'anteprima va mostrata anche quando git tratta il file come testo: per git è binario solo un file con un byte
    /// nullo all'inizio, e molti PDF non ne hanno. Le loro righe non dicono niente.
    pub fn replaces_text(self) -> bool {
        self == Self::Pdf
    }
}

/// Cosa c'è dietro a un'immagine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backdrop {
    None,
    /// Scacchiera, per le parti trasparenti.
    Checkerboard,
    /// Niente, e l'immagine (bianca) prende il colore del testo.
    Text,
}

struct Picture {
    texture: TextureHandle,
    /// Misure a grandezza piena: `texture` può essere rimpicciolita.
    full: egui::Vec2,
    backdrop: Backdrop,
}

impl Picture {
    fn new(ctx: &egui::Context, pixels: egui::ColorImage, backdrop: Backdrop) -> Self {
        let texture = ctx.load_texture("file-preview", pixels, TextureOptions::LINEAR);
        let full = texture.size_vec2();
        Self {
            texture,
            full,
            backdrop,
        }
    }
}

/// Pixel disegnati da `hayro`, per egui.
fn pixels_of(pixmap: &hayro::vello_cpu::Pixmap) -> egui::ColorImage {
    let size = [usize::from(pixmap.width()), usize::from(pixmap.height())];
    egui::ColorImage::from_rgba_premultiplied(size, pixmap.data_as_u8_slice())
}

/// Cosa si è saputo del file, da scrivere sopra l'anteprima.
#[derive(Debug)]
enum Facts {
    Image {
        size: (u32, u32),
    },
    Pdf {
        pages: usize,
    },
    Font {
        family: Option<String>,
        style: Option<String>,
        glyphs: usize,
        /// Font nello stesso file (più di uno in una raccolta `.ttc`).
        faces: usize,
    },
    Audio {
        format: &'static str,
        duration: std::time::Duration,
        kbps: Option<u32>,
        hertz: Option<u32>,
        channels: Option<u8>,
        bits: Option<u8>,
    },
}

impl Facts {
    fn describe(&self) -> Vec<String> {
        match self {
            Self::Image { size: (w, h) } => vec![format!("{w} × {h} px")],
            Self::Pdf { pages } => vec![tr().n_pages(*pages)],
            Self::Font {
                family,
                style,
                glyphs,
                faces,
            } => {
                let mut out: Vec<String> = family.iter().chain(style).cloned().collect();
                out.push(tr().n_glyphs(*glyphs));
                if *faces > 1 {
                    out.push(tr().n_fonts(*faces));
                }
                out
            }
            Self::Audio {
                format,
                duration,
                kbps,
                hertz,
                channels,
                bits,
            } => {
                let mut out = vec![(*format).to_owned(), duration_text(*duration)];
                out.extend(kbps.map(|n| format!("{n} kbps")));
                out.extend(hertz.map(|n| format!("{n} Hz")));
                out.extend(bits.map(|n| format!("{n} bit")));
                out.extend(channels.map(|n| tr().n_channels(n.into())));
                out
            }
        }
    }
}

/// `3:07`, `1:02:03`; sotto il minuto anche i decimi (`4.2 s`), perché molti suoni durano pochi istanti.
fn duration_text(duration: std::time::Duration) -> String {
    let tenths = (duration.as_millis() + 50) / 100;
    if tenths < 600 {
        return format!("{}.{} s", tenths / 10, tenths % 10);
    }
    let seconds = (duration.as_millis() + 500) / 1000;
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// File letto.
struct Loaded {
    facts: Facts,
    /// Manca se non c'è niente da disegnare.
    picture: Option<Picture>,
}

/// Un lato dell'anteprima.
enum Side {
    Missing,
    TooLarge(u64),
    Failed(String),
    Ready { bytes: u64, loaded: Loaded },
}

impl Side {
    /// Decodifica un lato e lo prepara per la scheda grafica.
    fn load(ctx: &egui::Context, bytes: FileBytes, kind: Kind, page: usize) -> Self {
        let data = match bytes {
            FileBytes::Missing => return Self::Missing,
            FileBytes::TooLarge(size) => return Self::TooLarge(size),
            FileBytes::Data(data) => data,
        };
        let bytes = data.len() as u64;
        // I file vengono da fuori: un difetto di un decoder su un file rovinato non deve lasciare l'attesa per sempre.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match kind {
            Kind::Image(format) => picture::load(ctx, &data, format),
            Kind::Pdf => pdf::load(ctx, data, page),
            Kind::Font => font::load(ctx, &data),
            Kind::Audio(format) => audio::load(&data, format),
        }));
        match result {
            Ok(Ok(loaded)) => Self::Ready { bytes, loaded },
            Ok(Err(e)) => Self::Failed(e),
            Err(_) => Self::Failed(tr().preview_decoder_failed().to_owned()),
        }
    }

    /// Pagine del file: 0 se non è un PDF.
    fn pages(&self) -> usize {
        match self {
            Self::Ready {
                loaded:
                    Loaded {
                        facts: Facts::Pdf { pages },
                        ..
                    },
                ..
            } => *pages,
            _ => 0,
        }
    }
}

// `TextureHandle` non implementa `Debug`.
impl std::fmt::Debug for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("Missing"),
            Self::TooLarge(bytes) => f.debug_tuple("TooLarge").field(bytes).finish(),
            Self::Failed(e) => f.debug_tuple("Failed").field(e).finish(),
            Self::Ready { loaded, .. } => f
                .debug_tuple("Ready")
                .field(&loaded.facts)
                .finish_non_exhaustive(),
        }
    }
}

type Sides = Result<[Side; 2], String>;

/// `K` identifica il contenuto: quando cambia, l'anteprima si rilegge. Intanto resta quella di prima, se non la si
/// toglie con [`Self::clear`].
#[derive(Debug)]
pub(crate) struct FilePreview<K> {
    /// Contenuto e pagina mostrati.
    shown: Option<((K, usize), Sides)>,
    task: Option<((K, usize), Task<Sides>)>,
    /// Pagina scelta di un PDF (da 0), la stessa per i due lati.
    page: usize,
}

impl<K> Default for FilePreview<K> {
    fn default() -> Self {
        Self {
            shown: None,
            task: None,
            page: 0,
        }
    }
}

impl<K: Copy + PartialEq> FilePreview<K> {
    /// Non mostra più niente, libera le immagini e torna alla prima pagina.
    pub fn clear(&mut self) {
        self.shown = None;
        self.page = 0;
    }

    /// Disegna l'anteprima di `content` nello spazio rimasto. Se non è già in memoria `reader` prepara la lettura dei
    /// due lati, eseguita in background con i byte massimi per lato.
    pub fn show<R>(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        content: K,
        kind: Kind,
        reader: impl FnOnce() -> R,
    ) where
        R: FnOnce(u64) -> Result<[FileBytes; 2], GitError> + Send + 'static,
    {
        let page = self.page;
        let key = (content, page);
        if let Some((k, task)) = &self.task
            && let Some(result) = task.take()
        {
            if *k == key {
                self.shown = Some((key, result));
            }
            self.task = None;
        }
        if self.task.is_none() && self.shown.as_ref().is_none_or(|(k, _)| *k != key) {
            let (read, ctx) = (reader(), ui.ctx().clone());
            let task = Task::spawn("file-preview", ui.ctx(), move || {
                let [old, new] = read(MAX_BYTES).map_err(|e| e.to_string())?;
                Ok([
                    Side::load(&ctx, old, kind, page),
                    Side::load(&ctx, new, kind, page),
                ])
            });
            self.task = Some((key, task));
        }
        let sides = match &self.shown {
            Some((_, Ok(sides))) => sides,
            Some((_, Err(e))) => return pane_note(ui, RichText::new(e).color(theme.ui.error)),
            None => {
                let text = RichText::new(tr().preview_loading());
                return pane_note(ui, text.color(theme.ui.text_muted));
            }
        };
        let pages = sides.iter().map(Side::pages).max().unwrap_or(0);
        let sides: Vec<(&str, &Side)> = [tr().detail_before(), tr().detail_after()]
            .into_iter()
            .zip(sides)
            .filter(|(_, side)| !matches!(side, Side::Missing))
            .collect();
        if sides.is_empty() {
            return;
        }
        egui::Frame::new()
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                if pages > 1 {
                    page_buttons(ui, theme, &mut self.page, pages);
                }
                ui.columns(sides.len(), |columns| {
                    for (ui, (name, side)) in columns.iter_mut().zip(sides) {
                        show_side(ui, theme, name, side);
                    }
                });
            });
    }
}

/// Pulsanti per cambiare pagina.
fn page_buttons(ui: &mut egui::Ui, theme: &Theme, page: &mut usize, pages: usize) {
    ui.horizontal(|ui| {
        let previous = egui::Button::new(Icon::Previous.rich()).small();
        if ui
            .add_enabled(*page > 0, previous)
            .on_hover_text(tr().preview_previous_page())
            .clicked()
        {
            *page -= 1;
        }
        let next = egui::Button::new(Icon::Next.rich()).small();
        if ui
            .add_enabled(*page + 1 < pages, next)
            .on_hover_text(tr().preview_next_page())
            .clicked()
        {
            *page += 1;
        }
        small_label(ui, tr().preview_page(*page + 1, pages), theme.ui.text_muted);
    });
}

fn show_side(ui: &mut egui::Ui, theme: &Theme, name: &str, side: &Side) {
    let (bytes, loaded) = match side {
        Side::Missing => return,
        Side::TooLarge(bytes) => {
            ui.label(RichText::new(tr().preview_too_large(name, *bytes)).color(theme.ui.text_muted));
            return;
        }
        Side::Failed(e) => {
            ui.label(RichText::new(tr().preview_failed(name, e)).color(theme.ui.error));
            return;
        }
        Side::Ready { bytes, loaded } => (*bytes, loaded),
    };
    let mut info = vec![name.to_owned()];
    info.extend(loaded.facts.describe());
    info.push(tr().detail_bytes(bytes));
    small_label(ui, info.join(" · "), theme.ui.text_muted);
    let Some(picture) = &loaded.picture else {
        let note = match &loaded.facts {
            Facts::Pdf { .. } => tr().preview_no_such_page(),
            Facts::Font { .. } => tr().preview_font_empty(),
            Facts::Image { .. } | Facts::Audio { .. } => return,
        };
        ui.label(RichText::new(note).color(theme.ui.text_muted));
        return;
    };
    // Intera nello spazio che c'è, mai ingrandita.
    let available = ui.available_size();
    let scale = (available.x / picture.full.x)
        .min(available.y / picture.full.y)
        .min(1.0);
    if scale <= 0.0 {
        return;
    }
    let size = (picture.full * scale).max(vec2(1.0, 1.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut image = egui::Image::new(&picture.texture);
    match picture.backdrop {
        Backdrop::None => {}
        Backdrop::Checkerboard => checkerboard(ui, theme, rect),
        Backdrop::Text => image = image.tint(theme.ui.text),
    }
    image.paint_at(ui, rect);
}

/// Scacchiera dietro a un'immagine trasparente: con due colori lontani tra loro si vedono sia le parti chiare sia quelle
/// scure, con qualunque tema.
fn checkerboard(ui: &egui::Ui, theme: &Theme, rect: egui::Rect) {
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(rect, theme.ui.window_bg);
    let (mut y, mut odd) = (rect.top(), false);
    while y < rect.bottom() {
        let mut x = rect.left() + if odd { CHECKER } else { 0.0 };
        while x < rect.right() {
            let cell = egui::Rect::from_min_size(egui::pos2(x, y), vec2(CHECKER, CHECKER));
            mesh.add_colored_rect(cell.intersect(rect), theme.ui.text_muted);
            x += CHECKER * 2.0;
        }
        y += CHECKER;
        odd = !odd;
    }
    ui.painter().add(mesh);
}
