use std::path::Path;
use std::sync::{Arc, OnceLock};

use egui::FontId;
use minisnap_core::render::EMBEDDED_FONT_BYTES;

/// System font that supplies the modifier key symbols Noto Sans lacks.
const SYMBOL_FONT_PATH: &str = "/System/Library/Fonts/Apple Symbols.ttf";

/// Name of the family that holds only the bundled face used by the export.
const ANNOTATION_FONT_FAMILY: &str = "annotation";

/// The family that holds only the bundled face, matching the export.
fn annotation_family() -> egui::FontFamily {
    egui::FontFamily::Name(ANNOTATION_FONT_FAMILY.into())
}

/// Font of annotation text at `size`, in the bundled face and nothing else.
pub(super) fn annotation_font(size: f32) -> FontId {
    FontId::new(size, annotation_family())
}

/// Font definitions with the bundled Noto Sans as the primary proportional
/// face and, when given, a symbol font directly after it.
fn font_definitions(symbol: Option<&'static [u8]>) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "noto_sans".to_owned(),
        Arc::new(egui::FontData::from_static(EMBEDDED_FONT_BYTES)),
    );
    let has_symbol = symbol.is_some();
    if let Some(bytes) = symbol {
        fonts.font_data.insert(
            "apple_symbols".to_owned(),
            Arc::new(egui::FontData::from_static(bytes)),
        );
    }

    let proportional = fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default();
    proportional.insert(0, "noto_sans".to_owned());
    if has_symbol {
        proportional.insert(1, "apple_symbols".to_owned());
    }
    // Annotation text must lay out with the same face as the export, without
    // the symbol fallback the chrome gets.
    fonts
        .families
        .insert(annotation_family(), vec!["noto_sans".to_owned()]);
    fonts
}

/// Read a font file, or log why it could not be read.
fn read_symbol_font(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "the system symbol font could not be read"
            );
            None
        }
    }
}

/// Font definitions with the bundled Noto Sans as the primary proportional face.
pub fn embedded_font_definitions() -> egui::FontDefinitions {
    static SYMBOL_FONT: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    let symbol = SYMBOL_FONT
        .get_or_init(|| read_symbol_font(Path::new(SYMBOL_FONT_PATH)))
        .as_deref();
    font_definitions(symbol)
}

/// Install the bundled font so canvas text matches the exported render.
pub fn configure_egui_fonts(ctx: &egui::Context) {
    ctx.set_fonts(embedded_font_definitions());
}

#[cfg(test)]
#[path = "fonts_tests.rs"]
mod tests;
