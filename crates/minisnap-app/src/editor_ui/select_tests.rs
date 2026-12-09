//! Tests for the `Select` tool and the layer drag handlers.

use std::sync::Arc;

use egui::Pos2;
use image::{Rgba, RgbaImage};
use minisnap_core::document::{Annotation, AnnotationRect, EditCommand};

use crate::editor_state::{SelectedItem, ToolKind};

use super::super::test_helpers::{
    click_canvas_at, editor_context, image_screen_rect, pointer_button, run_editor_cursor,
    run_frame, settled_canvas_transform, test_state,
};

#[test]
fn test_select_tool_click_selects_top_visible_layer_and_delete_removes_it() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([50.0, 50.0], [100.0, 100.0])
        .expect("the test rect is finite");
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(RgbaImage::from_pixel(50, 50, Rgba([10, 20, 30, 255]))),
            rect,
            name: "Image 2".to_string(),
        })
        .expect("the second layer is added");
    let id = state
        .document
        .layers()
        .last()
        .expect("the added layer is last")
        .id;
    state.select_tool(ToolKind::Select);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen([75.0, 75.0]));
    click_canvas_at(&ctx, &mut state, target);

    assert_eq!(
        state.selection,
        Some(SelectedItem::Layer(id)),
        "a click on the top visible layer selects it"
    );
    assert!(
        state.delete_selection().expect("the layer is deletable"),
        "Delete removes the selected layer"
    );
    assert_eq!(state.document.layers().len(), 1);
    assert_eq!(state.selection, None);
}

#[test]
fn test_select_tool_commits_a_layer_drag_that_finishes_in_one_frame() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([50.0, 50.0], [100.0, 100.0])
        .expect("the test rect is finite");
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(RgbaImage::from_pixel(50, 50, Rgba([1, 2, 3, 255]))),
            rect,
            name: "Image 2".to_string(),
        })
        .expect("the second layer is added");
    let id = state.document.layers().last().expect("the layer").id;
    state.select_tool(ToolKind::Select);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let start = Pos2::from(transform.image_to_screen([75.0, 75.0]));
    let end = Pos2::from(transform.image_to_screen([100.0, 100.0]));
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
            egui::Event::PointerMoved(end),
            pointer_button(end, false),
        ],
    );

    let moved = state
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert!(
        moved.min[0] > 50.0 && moved.min[1] > 50.0,
        "a drag that starts and finishes in one frame commits"
    );
}

#[test]
fn test_select_hover_shows_the_resize_cursor_on_a_handle_past_the_image_edge() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([150.0, 100.0], [200.0, 150.0])
        .expect("the test rect is finite");
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels: Arc::new(RgbaImage::from_pixel(50, 50, Rgba([1, 2, 3, 255]))),
            rect,
            name: "Image 2".to_string(),
        })
        .expect("the second layer is added");
    let id = state.document.layers().last().expect("the layer").id;
    state.select_layer(id);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let handle = image_screen_rect(&transform).right_bottom() + egui::vec2(2.0, 2.0);
    let cursor = run_editor_cursor(&ctx, &mut state, vec![egui::Event::PointerMoved(handle)]);

    assert_eq!(
        cursor,
        egui::CursorIcon::ResizeNwSe,
        "a corner handle past the image edge shows its resize cursor"
    );
}

#[test]
fn test_select_tool_ignores_an_annotation_body_clipped_outside_the_image() {
    let ctx = editor_context();
    let mut state = test_state(40, 30);
    state.document.annotations.push(Annotation::Arrow {
        start: [60.0, 40.0],
        end: [140.0, 40.0],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    });
    state.select_tool(ToolKind::Select);

    let transform = settled_canvas_transform(&ctx, &mut state);
    let outside = Pos2::from(transform.image_to_screen([100.0, 40.0]));
    click_canvas_at(&ctx, &mut state, outside);
    assert_eq!(
        state.selection, None,
        "an annotation body clipped outside the image has no visible ink"
    );

    state.document.annotations[0] = Annotation::Arrow {
        start: [10.0, 10.0],
        end: [30.0, 10.0],
        color: [255, 0, 0, 255],
        stroke_width: 6.0,
    };
    let transform = settled_canvas_transform(&ctx, &mut state);
    let inside = Pos2::from(transform.image_to_screen([20.0, 10.0]));
    click_canvas_at(&ctx, &mut state, inside);
    assert!(
        matches!(state.selection, Some(SelectedItem::Annotation(0))),
        "a visible annotation body is still selectable"
    );
}
