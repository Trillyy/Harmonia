//! Anteprima dei PDF: una pagina alla volta.

use harmonia_i18n::tr;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

use super::{Backdrop, Facts, Loaded, MAX_SIDE, Picture, pixels_of};

/// Ingrandimento massimo rispetto alla misura di stampa (72 punti per pollice): oltre non si legge meglio.
const MAX_SCALE: f32 = 2.0;

/// Disegna la pagina `page` (da 0). Se questa versione ne ha meno, resta solo il numero delle pagine.
pub(super) fn load(ctx: &egui::Context, data: Vec<u8>, page: usize) -> Result<Loaded, String> {
    let pdf = Pdf::new(data).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => {
            tr().preview_pdf_password().to_owned()
        }
        e => e.to_string(),
    })?;
    let pages = pdf.pages();
    let facts = Facts::Pdf { pages: pages.len() };
    let Some(page) = pages.get(page) else {
        return Ok(Loaded { facts, picture: None });
    };
    let (width, height) = page.render_dimensions();
    #[allow(clippy::cast_precision_loss)]
    let scale = (MAX_SIDE as f32 / width.max(height)).min(MAX_SCALE);
    // Una pagina lunghissima e stretta si ridurrebbe a zero pixel.
    let at_least_one = |side: f32| (side * scale).max(1.0) / side;
    let pixmap = render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: at_least_one(width),
            y_scale: at_least_one(height),
            bg_color: WHITE,
        },
    );
    Ok(Loaded {
        facts,
        picture: Some(Picture::new(ctx, pixels_of(&pixmap), Backdrop::None)),
    })
}
