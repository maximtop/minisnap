use super::*;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::Color32;
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{Annotation, EditCommand};
use minisnap_core::render::EMBEDDED_FONT_BYTES;

use super::super::draw_editor_ui;
use super::super::test_helpers::{test_state, text_shapes};
use crate::document_texture::EditorTextures;

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "minisnap-editor-ui-{label}-{}-{nanos}-{sequence}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp directory creation succeeds");
    dir
}

#[test]
fn test_committed_text_annotation_paints_in_the_annotation_family() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [10.0, 10.0],
            content: "a label".to_string(),
            color: [33, 33, 33, 255],
            font_size: 24.0,
            rotation_radians: 0.0,
        }))
        .expect("the annotation is added");

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    });
    let ink_color = Color32::from_rgba_unmultiplied(33, 33, 33, 255);
    let text = text_shapes(shapes)
        .into_iter()
        .find(|text| text.override_text_color == Some(ink_color) && text.galley.text() == "a")
        .expect("the committed label is painted on the canvas");

    assert_eq!(
        text.galley.job.sections[0].format.font_id.family,
        annotation_family(),
        "annotation text must use the family that holds only the export face"
    );
    assert_ne!(
        text.galley.job.sections[0].format.font_id.family,
        egui::FontFamily::Proportional,
        "annotation text must not use the chrome family with its symbol fallback"
    );
}

#[test]
fn test_configure_egui_fonts_registers_embedded_font() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);

    let fonts = embedded_font_definitions();
    let font = fonts
        .font_data
        .get("noto_sans")
        .expect("the embedded font is registered");
    assert_eq!(font.font.as_ref(), EMBEDDED_FONT_BYTES);

    let proportional = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .expect("the proportional family exists");
    assert_eq!(proportional.first().map(String::as_str), Some("noto_sans"));
}

#[test]
fn test_embedded_fonts_cover_modifier_glyphs() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::test_support::run_frame(&ctx, Vec::new(), |_| {});

    assert!(
        ctx.fonts(|fonts| fonts.has_glyphs(&egui::FontId::proportional(13.0), "⌥⇧⌃⌘")),
        "the configured fonts must cover the modifier symbols"
    );
}

#[test]
fn test_read_symbol_font_returns_none_for_a_missing_file() {
    let dir = unique_temp_dir("symbol-font-missing");
    let path = dir.join("Apple Symbols.ttf");

    assert!(
        read_symbol_font(&path).is_none(),
        "a font file that is not there must be reported as absent"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_font_definitions_place_the_symbol_font_right_after_noto_sans_when_present() {
    let bytes: &'static [u8] = &[1, 2, 3, 4];
    let fonts = font_definitions(Some(bytes));

    let proportional = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .expect("the proportional family exists");
    assert_eq!(proportional.first().map(String::as_str), Some("noto_sans"));
    assert_eq!(
        proportional.get(1).map(String::as_str),
        Some("apple_symbols"),
        "the symbol font must come directly after the bundled face"
    );

    let registered = fonts
        .font_data
        .get("apple_symbols")
        .expect("the symbol font data is registered");
    assert_eq!(registered.font.as_ref(), bytes);
}

#[test]
fn test_font_definitions_omit_the_symbol_font_when_absent() {
    let fonts = font_definitions(None);

    let proportional = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .expect("the proportional family exists");
    assert_eq!(proportional.first().map(String::as_str), Some("noto_sans"));
    assert!(
        !proportional.iter().any(|name| name == "apple_symbols"),
        "an absent symbol font must not join the proportional family"
    );
    assert!(
        !fonts.font_data.contains_key("apple_symbols"),
        "an absent symbol font must not register any data"
    );
}
