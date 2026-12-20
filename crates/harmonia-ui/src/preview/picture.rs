//! Anteprima delle immagini: il primo fotogramma o la prima pagina, rimpiccioliti se servono.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use super::{Backdrop, Facts, Loaded, MAX_SIDE, Picture};

/// Memoria massima di un'immagine decodificata: un file piccolo può dichiarare misure enormi.
const MAX_DECODED: u64 = 512 * 1024 * 1024;

pub(super) fn load(ctx: &egui::Context, data: &[u8], format: ImageFormat) -> Result<Loaded, String> {
    let image = decode(data, format).map_err(|e| e.to_string())?;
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
    let backdrop = if transparent {
        Backdrop::Checkerboard
    } else {
        Backdrop::None
    };
    let mut picture = Picture::new(ctx, pixels, backdrop);
    #[allow(clippy::cast_precision_loss)]
    {
        picture.full = egui::vec2(size.0 as f32, size.1 as f32);
    }
    Ok(Loaded {
        facts: Facts::Image { size },
        picture: Some(picture),
    })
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
