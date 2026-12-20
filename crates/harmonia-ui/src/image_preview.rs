//! Anteprima dei file immagine: le versioni prima e dopo una modifica, affiancate.
//!
//! Lettura, decodifica e rimpicciolimento avvengono in background e solo per il file mostrato, uno alla volta:
//! scorrendo in fretta un elenco di immagini non si accumulano decodifiche. In memoria restano solo le due mostrate.

use std::io::Cursor;

use egui::{RichText, Sense, TextureHandle, TextureOptions, vec2};
use harmonia_core::diff::FileBytes;
use harmonia_core::repo::GitPath;
use harmonia_git::GitError;
use harmonia_i18n::tr;
use harmonia_theme::Theme;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use crate::detail_view::pane_note;
use crate::task::Task;
use crate::widgets::small_label;

/// Oltre questa dimensione il file non si legge.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
/// Memoria massima di un'immagine decodificata: un file piccolo può dichiarare misure enormi.
const MAX_DECODED: u64 = 512 * 1024 * 1024;
/// Lato massimo, in pixel, dell'immagine passata alla scheda grafica: una più grande bloccherebbe un frame.
const MAX_SIDE: u32 = 1536;
/// Lato dei quadretti dietro alle parti trasparenti.
const CHECKER: f32 = 12.0;

/// Formato dell'immagine `path` secondo l'estensione; `None` se non se ne può mostrare l'anteprima.
pub(crate) fn format_of(path: &GitPath) -> Option<ImageFormat> {
    ImageFormat::from_path(&*path.file_name())
        .ok()
        .filter(ImageFormat::reading_enabled)
}

/// Un lato dell'anteprima.
enum Side {
    Missing,
    TooLarge(u64),
    Failed(String),
    Image {
        texture: TextureHandle,
        /// Misure originali: `texture` può essere rimpicciolita.
        size: (u32, u32),
        bytes: u64,
        /// Ha parti trasparenti.
        transparent: bool,
    },
}

// `TextureHandle` non implementa `Debug`.
impl std::fmt::Debug for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("Missing"),
            Self::TooLarge(bytes) => f.debug_tuple("TooLarge").field(bytes).finish(),
            Self::Failed(e) => f.debug_tuple("Failed").field(e).finish(),
            Self::Image { size, .. } => f
                .debug_struct("Image")
                .field("size", size)
                .finish_non_exhaustive(),
        }
    }
}

type Sides = Result<[Side; 2], String>;

/// `K` identifica il contenuto: quando cambia, l'anteprima si rilegge. Intanto resta quella di prima, se non la si
/// toglie con [`Self::clear`].
#[derive(Debug)]
pub(crate) struct ImagePreview<K> {
    shown: Option<(K, Sides)>,
    task: Option<(K, Task<Sides>)>,
}

impl<K> Default for ImagePreview<K> {
    fn default() -> Self {
        Self {
            shown: None,
            task: None,
        }
    }
}

impl<K: Copy + PartialEq> ImagePreview<K> {
    /// Non mostra più niente e libera le immagini.
    pub fn clear(&mut self) {
        self.shown = None;
    }

    /// Disegna l'anteprima di `key` nello spazio rimasto. Se non è già in memoria `reader` prepara la lettura dei due
    /// lati, eseguita in background con i byte massimi per lato.
    pub fn show<R>(
        &mut self,
        ui: &mut egui::Ui,
        theme: &Theme,
        key: K,
        format: ImageFormat,
        reader: impl FnOnce() -> R,
    ) where
        R: FnOnce(u64) -> Result<[FileBytes; 2], GitError> + Send + 'static,
    {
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
            let task = Task::spawn("image-preview", ui.ctx(), move || {
                let [old, new] = read(MAX_BYTES).map_err(|e| e.to_string())?;
                Ok([load(&ctx, old, format), load(&ctx, new, format)])
            });
            self.task = Some((key, task));
        }
        let sides = match &self.shown {
            Some((_, Ok(sides))) => sides,
            Some((_, Err(e))) => return pane_note(ui, RichText::new(e).color(theme.ui.error)),
            None => {
                let text = RichText::new(tr().detail_image_loading());
                return pane_note(ui, text.color(theme.ui.text_muted));
            }
        };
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
                ui.columns(sides.len(), |columns| {
                    for (ui, (name, side)) in columns.iter_mut().zip(sides) {
                        show_side(ui, theme, name, side);
                    }
                });
            });
    }
}

fn show_side(ui: &mut egui::Ui, theme: &Theme, name: &str, side: &Side) {
    let (texture, size, bytes, transparent) = match side {
        Side::Missing => return,
        Side::TooLarge(bytes) => {
            ui.label(RichText::new(tr().detail_image_too_large(name, *bytes)).color(theme.ui.text_muted));
            return;
        }
        Side::Failed(e) => {
            ui.label(RichText::new(tr().detail_image_failed(name, e)).color(theme.ui.error));
            return;
        }
        Side::Image {
            texture,
            size,
            bytes,
            transparent,
        } => (texture, *size, *bytes, *transparent),
    };
    small_label(ui, tr().detail_image_info(name, size, bytes), theme.ui.text_muted);
    // Intera nello spazio che c'è, mai ingrandita.
    #[allow(clippy::cast_precision_loss)]
    let full = vec2(size.0 as f32, size.1 as f32);
    let available = ui.available_size();
    let scale = (available.x / full.x).min(available.y / full.y).min(1.0);
    if scale <= 0.0 {
        return;
    }
    let (rect, _) = ui.allocate_exact_size((full * scale).max(vec2(1.0, 1.0)), Sense::hover());
    if transparent {
        checkerboard(ui, theme, rect);
    }
    egui::Image::new(texture).paint_at(ui, rect);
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

/// Decodifica un lato e lo prepara per la scheda grafica.
fn load(ctx: &egui::Context, bytes: FileBytes, format: ImageFormat) -> Side {
    let data = match bytes {
        FileBytes::Missing => return Side::Missing,
        FileBytes::TooLarge(size) => return Side::TooLarge(size),
        FileBytes::Data(data) => data,
    };
    let image = match decode(&data, format) {
        Ok(image) => image,
        Err(e) => return Side::Failed(e.to_string()),
    };
    let size = (image.width(), image.height());
    let image = if size.0.max(size.1) > MAX_SIDE {
        image.thumbnail(MAX_SIDE, MAX_SIDE)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    let transparent = rgba.pixels().any(|p| p.0[3] < u8::MAX);
    let pixels = egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    );
    Side::Image {
        texture: ctx.load_texture("image-preview", pixels, TextureOptions::LINEAR),
        size,
        bytes: data.len() as u64,
        transparent,
    }
}

/// Il formato si riconosce dal contenuto (un `.png` può essere un JPEG rinominato); `format` vale per quelli che non si
/// riconoscono, come TGA.
fn decode(data: &[u8], format: ImageFormat) -> image::ImageResult<DynamicImage> {
    let format = image::guess_format(data).unwrap_or(format);
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    if decoder.total_bytes() > MAX_DECODED {
        let kind = image::error::LimitErrorKind::InsufficientMemory;
        return Err(image::ImageError::Limits(image::error::LimitError::from_kind(
            kind,
        )));
    }
    // Le foto possono essere salvate ruotate, con il verso giusto nei metadati.
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}
