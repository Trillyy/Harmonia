//! Anteprima dei font: un testo di esempio a più grandezze, o i primi caratteri se il font non ha l'alfabeto latino.
//!
//! Le lettere si disegnano qui e non con egui: aggiungerle ai font dell'app ne ricostruirebbe l'atlante.

use hayro::kurbo::{Affine, BezPath};
use hayro::vello_cpu::color::palette::css::{TRANSPARENT, WHITE};
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::{FileRef, TableProvider};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use super::{Backdrop, Facts, Loaded, MAX_SIDE, Picture, pixels_of};

const PANGRAM: &str = "The quick brown fox jumps over the lazy dog. 0123456789";
/// Righe di esempio, con la grandezza in pixel.
const SAMPLE: &[(f32, &str)] = &[
    (72.0, "AaBbCcDdEe 123"),
    (36.0, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
    (36.0, "abcdefghijklmnopqrstuvwxyz"),
    (36.0, "àèéìòù ñçßøå 0123456789"),
    (36.0, ".,;:!? & @ # € $ % ( ) [ ] { } / \\ < > = + - * _"),
    (28.0, PANGRAM),
    (20.0, PANGRAM),
    (14.0, PANGRAM),
];
/// Per i font senza alfabeto latino (icone, simboli, altre scritture): caratteri mostrati, per riga e grandezza.
const OTHER_CHARS: usize = 160;
const OTHER_PER_LINE: usize = 16;
const OTHER_SIZE: f32 = 48.0;
/// Spazio tra loro: le icone occupano tutta la loro larghezza e si toccherebbero.
const OTHER_GAP: f32 = 12.0;
/// Margine attorno al testo.
const MARGIN: f32 = 12.0;

pub(super) fn load(ctx: &egui::Context, data: &[u8]) -> Result<Loaded, String> {
    // Una raccolta (`.ttc`) contiene più font: si mostra il primo.
    let faces = FileRef::new(data).map_err(|e| e.to_string())?.fonts().count();
    let font = FontRef::from_index(data, 0).map_err(|e| e.to_string())?;
    let name = |id| {
        font.localized_strings(id)
            .english_or_first()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
    };
    let facts = Facts::Font {
        family: name(StringId::TYPOGRAPHIC_FAMILY_NAME).or_else(|| name(StringId::FAMILY_NAME)),
        style: name(StringId::TYPOGRAPHIC_SUBFAMILY_NAME).or_else(|| name(StringId::SUBFAMILY_NAME)),
        glyphs: font.maxp().map(|t| t.num_glyphs()).unwrap_or_default().into(),
        faces,
    };
    let picture = draw(&font).map(|pixmap| Picture::new(ctx, pixels_of(&pixmap), Backdrop::Text));
    Ok(Loaded { facts, picture })
}

/// Righe da disegnare: grandezza, spazio in più tra i caratteri e testo.
fn lines(font: &FontRef<'_>) -> Vec<(f32, f32, String)> {
    let charmap = font.charmap();
    if "Aa".chars().all(|c| charmap.map(c).is_some()) {
        return SAMPLE
            .iter()
            .map(|(size, text)| (*size, 0.0, (*text).to_owned()))
            .collect();
    }
    let outlines = font.outline_glyphs();
    let chars: Vec<char> = charmap
        .mappings()
        .filter(|(_, glyph)| outlines.get(*glyph).is_some())
        .filter_map(|(c, _)| char::from_u32(c))
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take(OTHER_CHARS)
        .collect();
    chars
        .chunks(OTHER_PER_LINE)
        .map(|line| (OTHER_SIZE, OTHER_GAP, line.iter().collect()))
        .collect()
}

/// Disegna il testo in bianco su trasparente: il colore lo dà il tema quando si mostra. `None` se il font non ha niente
/// da disegnare (es. solo bitmap).
fn draw(font: &FontRef<'_>) -> Option<Pixmap> {
    let location = LocationRef::default();
    let (charmap, outlines) = (font.charmap(), font.outline_glyphs());
    let mut paths = Vec::new();
    let (mut y, mut width) = (MARGIN, 0.0_f32);
    #[allow(clippy::cast_precision_loss)]
    let max_side = MAX_SIDE as f32;
    for (px, gap, text) in lines(font) {
        let size = Size::new(px);
        let metrics = font.metrics(size, location);
        let advances = font.glyph_metrics(size, location);
        // Misure assurde nel file non devono spostare tutto fuori dall'immagine.
        let ascent = metrics.ascent.clamp(px * 0.5, px * 2.0);
        let descent = (-metrics.descent).clamp(px * 0.1, px);
        if y + ascent + descent + MARGIN > max_side {
            break;
        }
        let mut x = MARGIN;
        for glyph in text.chars().filter_map(|c| charmap.map(c)) {
            let advance = advances
                .advance_width(glyph)
                .unwrap_or(px * 0.5)
                .clamp(0.0, px * 3.0);
            if x + advance + MARGIN > max_side {
                break;
            }
            let mut pen = Pen::default();
            if let Some(outline) = outlines.get(glyph)
                && outline
                    .draw(DrawSettings::unhinted(size, location), &mut pen)
                    .is_ok()
                && !pen.0.elements().is_empty()
            {
                paths.push(((x, y + ascent), pen.0));
            }
            x += advance + gap;
        }
        width = width.max(x);
        y += (ascent + descent) * 1.15;
    }
    if paths.is_empty() {
        return None;
    }
    // Entro MAX_SIDE per costruzione.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (width, height) = ((width + MARGIN).ceil() as u16, (y + MARGIN).ceil() as u16);
    let mut canvas = RenderContext::new(width, height);
    canvas.set_paint(WHITE);
    for ((x, y), path) in &paths {
        // Nei font l'asse verticale va verso l'alto.
        canvas.set_transform(Affine::new([1.0, 0.0, 0.0, -1.0, f64::from(*x), f64::from(*y)]));
        canvas.fill_path(path);
    }
    canvas.flush();
    let mut pixmap = Pixmap::new(width, height);
    canvas.render_with(
        &mut pixmap,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(TRANSPARENT),
            ..Default::default()
        },
    );
    Some(pixmap)
}

/// Raccoglie il contorno di un glifo.
#[derive(Default)]
struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to((cx0, cy0), (x, y));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to((cx0, cy0), (cx1, cy1), (x, y));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}
