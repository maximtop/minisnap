use image::{Rgba, RgbaImage};

use super::super::test_helpers::{draw_editor_frame, editor_context, run_frame, test_state};
use crate::editor_state::{SelectedItem, ToolKind};
use crate::test_support::{click_widget, frame_texts};

fn pasted_layer() -> RgbaImage {
    RgbaImage::from_pixel(20, 10, Rgba([200, 10, 10, 255]))
}

#[test]
fn test_layers_panel_hidden_for_one_layer_and_opens_for_two() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    run_frame(&ctx, &mut state, Vec::new());
    assert!(
        crate::test_support::widget_rect("layers_toggle").is_none(),
        "one layer hides the toolbar toggle"
    );
    assert!(
        crate::test_support::widget_rect("layers_close").is_none(),
        "one layer hides the panel"
    );

    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    run_frame(&ctx, &mut state, Vec::new());
    assert!(
        crate::test_support::widget_rect("layers_toggle").is_some(),
        "two layers show the toolbar toggle"
    );
    assert!(
        crate::test_support::widget_rect("layers_close").is_some(),
        "two layers open the panel"
    );
}

#[test]
fn test_layers_panel_renders_top_to_bottom_and_disables_last_visible() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    run_frame(&ctx, &mut state, Vec::new());

    let top_row = crate::test_support::widget_rect("layer_row_0").expect("the top row is drawn");
    let bottom_row =
        crate::test_support::widget_rect("layer_row_1").expect("the bottom row is drawn");
    assert!(
        top_row.top() < bottom_row.top(),
        "the panel lists the top layer first"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(texts.iter().any(|text| text.contains("Image 2")));
    assert!(texts.iter().any(|text| text.contains("Image 1")));

    let top = state.document.layers()[1].id;
    state
        .toggle_layer_visibility(top)
        .expect("the top layer hides");
    run_frame(&ctx, &mut state, Vec::new());
    assert_eq!(
        crate::test_support::widget_enabled("layer_eye_1"),
        Some(false),
        "the eye of the last visible layer is disabled"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_delete_1"),
        Some(false),
        "the delete of the last visible layer is disabled"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_delete_0"),
        Some(true),
        "a hidden layer stays deletable"
    );
    let visible_before = state.document.visible_layer_count();
    click_widget(&ctx, "layer_eye_1", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(
        state.document.visible_layer_count(),
        visible_before,
        "the disabled eye changes nothing"
    );
}

#[test]
fn test_layers_panel_actions_select_toggle_reorder_and_delete() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    let base = state.document.layers()[0].id;
    let top = state.document.layers()[1].id;

    click_widget(&ctx, "layer_row_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.selection, Some(SelectedItem::Layer(top)));
    assert_eq!(state.active_tool, ToolKind::Select);

    click_widget(&ctx, "layer_eye_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        !state
            .document
            .layer_by_id(top)
            .expect("the layer stays")
            .visible,
        "the eye hides the layer"
    );
    click_widget(&ctx, "layer_eye_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        state
            .document
            .layer_by_id(top)
            .expect("the layer stays")
            .visible,
        "the eye shows the layer again"
    );

    click_widget(&ctx, "layer_row_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    click_widget(&ctx, "layers_order_down", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(
        state.document.layer_index(top),
        Some(0),
        "the down button moves the selected layer toward the back"
    );
    click_widget(&ctx, "layers_order_up", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(
        state.document.layer_index(top),
        Some(1),
        "the up button moves the selected layer toward the front"
    );

    click_widget(&ctx, "layer_row_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    click_widget(&ctx, "layer_delete_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.document.layers().len(), 1);
    assert_eq!(state.document.layers()[0].id, base);
    assert!(!state.layers_panel_open, "one layer hides the panel again");
}
