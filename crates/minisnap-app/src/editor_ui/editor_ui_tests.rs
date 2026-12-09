use super::*;

use minisnap_core::config::UploadDestination;

use crate::editor_state::ToolKind;

use super::test_helpers::{command_modifiers, key_event, run_frame, test_state};
use crate::document_texture::EditorTextures;

#[test]
fn test_draw_editor_ui_renders_without_panic_and_handles_copy_and_save_shortcuts() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(120, 90);

    assert_eq!(
        run_frame(&ctx, &mut state, vec![egui::Event::Copy]),
        EditorAction::Copy
    );
    assert_eq!(
        run_frame(
            &ctx,
            &mut state,
            vec![key_event(egui::Key::S, command_modifiers())]
        ),
        EditorAction::Save
    );
    assert_eq!(run_frame(&ctx, &mut state, Vec::new()), EditorAction::None);
}

#[test]
fn test_editor_bars_fit_the_reserved_height() {
    let screen_height = crate::test_support::HEADLESS_SCREEN[1];
    let chrome = 2.0 * crate::theme::BAR_HEIGHT;
    #[cfg(feature = "gdrive")]
    let destinations = [UploadDestination::Sftp, UploadDestination::GDrive];
    #[cfg(not(feature = "gdrive"))]
    let destinations = [UploadDestination::Sftp];
    for pixels_per_point in [1.0, 2.0] {
        for destination in destinations {
            for tool in [ToolKind::Arrow, ToolKind::Text] {
                let ctx = egui::Context::default();
                configure_egui_fonts(&ctx);
                crate::icons::install(&ctx).expect("the embedded icon masks install");
                ctx.set_pixels_per_point(pixels_per_point);
                let mut state = test_state(100, 100);
                state.select_tool(tool);
                let mut draw = |ctx: &egui::Context| {
                    let _ = draw_editor_ui(
                        ctx,
                        &mut state,
                        &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                        pixels_per_point,
                        destination,
                    );
                };

                for width in [
                    crate::window_host::MIN_WINDOW_WIDTH,
                    crate::window_host::MIN_WINDOW_WIDTH + 1.0,
                    900.0,
                    1000.0,
                ] {
                    let screen = [width, screen_height];
                    // The first frame after setting the scale redraws a zoomed
                    // screen; the next two frames settle the panel heights.
                    for _ in 0..3 {
                        crate::test_support::run_frame_with_screen(
                            &ctx,
                            screen,
                            Vec::new(),
                            &mut draw,
                        );
                    }

                    let canvas =
                        crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
                    let toolbar = canvas.top();
                    let action_bar = screen_height - canvas.bottom();
                    assert!(
                        (toolbar - crate::theme::BAR_HEIGHT).abs() <= 1.0,
                        "at width {width}, {pixels_per_point} pixels per point, \
                         {destination:?} and {tool:?} the toolbar must occupy {} points, \
                         measured {toolbar}",
                        crate::theme::BAR_HEIGHT
                    );
                    assert!(
                        (action_bar - crate::theme::BAR_HEIGHT).abs() <= 1.0,
                        "at width {width}, {pixels_per_point} pixels per point, \
                         {destination:?} and {tool:?} the action bar must occupy {} points, \
                         measured {action_bar}",
                        crate::theme::BAR_HEIGHT
                    );
                    let measured = toolbar + action_bar;
                    assert!(
                        (measured - chrome).abs() <= 1.0,
                        "at width {width}, {pixels_per_point} pixels per point, \
                         {destination:?} and {tool:?} the bars must occupy {chrome} points, \
                         measured {measured}"
                    );

                    for key in ["undo", "redo", "save", "copy"] {
                        let rect = crate::test_support::widget_rect(key)
                            .unwrap_or_else(|| panic!("`{key}` must be recorded"));
                        assert!(
                            rect.top() >= 0.0
                                && rect.left() >= 0.0
                                && rect.bottom() <= screen_height
                                && rect.right() <= width,
                            "at width {width}, {pixels_per_point} pixels per point, \
                             {destination:?} and {tool:?} `{key}` {rect:?} must stay on screen"
                        );
                    }
                }
            }
        }
    }
}
