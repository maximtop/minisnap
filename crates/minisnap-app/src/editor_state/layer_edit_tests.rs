use std::sync::Arc;

use image::{Rgba, RgbaImage};
use minisnap_core::document::{
    Annotation, AnnotationRect, DocumentError, EditCommand, LayerId, MAX_IMAGE_DIM,
};

use super::*;
use crate::editor_state::test_helpers::{arrow, editor};
use crate::editor_state::{
    ActiveDraft, Corner, CropDraft, CropDrag, EditorNotice, LayerGrip, SelectedItem, TextDraft,
    TextPlacement, ToolKind,
};

fn rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

/// Add a fully opaque layer and return its identity.
fn add_layer(state: &mut EditorState, bounds: AnnotationRect) -> LayerId {
    let width = bounds.width().max(1.0) as u32;
    let height = bounds.height().max(1.0) as u32;
    let pixels = Arc::new(RgbaImage::from_pixel(
        width,
        height,
        Rgba([40, 80, 120, 255]),
    ));
    let name = state.document.next_layer_name();
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels,
            rect: bounds,
            name,
        })
        .expect("the layer is added");
    state
        .document
        .layers()
        .last()
        .expect("the added layer is last")
        .id
}

#[test]
fn test_select_tool_prioritizes_annotations_before_top_visible_layer() {
    let mut state = editor(100, 80);
    state
        .document
        .apply(EditCommand::AddAnnotation(arrow(
            [10.0, 10.0],
            [40.0, 10.0],
        )))
        .expect("the arrow is added");
    let base = state.document.layers()[0].id;
    let top = add_layer(&mut state, rect([50.0, 0.0], [90.0, 80.0]));
    let hidden = add_layer(&mut state, rect([0.0, 0.0], [100.0, 80.0]));
    state
        .document
        .apply(EditCommand::SetLayerVisibility {
            id: hidden,
            visible: false,
        })
        .expect("the top layer is hidden");

    let on_arrow = state
        .select_for_select_tool([25.0, 10.0], 5.0, 1.0, true)
        .expect("the arrow is hit first");
    assert!(
        matches!(on_arrow, SelectTarget::Annotation(index, _) if index == 0),
        "the annotation wins over the layers below it"
    );

    let on_top_layer = state
        .select_for_select_tool([70.0, 40.0], 5.0, 1.0, true)
        .expect("the visible layer is hit");
    assert!(
        matches!(on_top_layer, SelectTarget::Layer(id, LayerGrip::Body) if id == top),
        "the topmost visible layer wins where layers overlap"
    );

    let over_hidden = state
        .select_for_select_tool([5.0, 70.0], 5.0, 1.0, true)
        .expect("the base layer is hit");
    assert!(
        matches!(over_hidden, SelectTarget::Layer(id, LayerGrip::Body) if id == base),
        "a hidden layer is skipped even where it would be topmost"
    );
}

#[test]
fn test_layer_corner_resize_scales_proportionally_and_clamps_bounds() {
    let mut state = editor(400, 300);
    let id = add_layer(&mut state, rect([100.0, 100.0], [200.0, 150.0]));
    state.selection = Some(SelectedItem::Layer(id));

    state.begin_layer_drag(id, LayerGrip::Corner(Corner::BottomRight), [200.0, 150.0]);
    state.update_layer_drag([300.0, 200.0]);
    assert!(state.finish_layer_drag().expect("the resize commits"));
    let resized = state
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert_eq!(
        resized.min,
        [100.0, 100.0],
        "the opposite corner stays anchored"
    );
    assert_eq!(resized.max, [300.0, 200.0], "the aspect ratio holds");

    state.begin_layer_drag(id, LayerGrip::Corner(Corner::BottomRight), [300.0, 200.0]);
    state.update_layer_drag([105.0, 105.0]);
    assert!(state.finish_layer_drag().expect("the small resize commits"));
    let shrunk = state
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert_eq!(shrunk.width(), 32.0);
    assert_eq!(shrunk.height(), 16.0);
    assert_eq!(
        shrunk.width().min(shrunk.height()),
        MIN_LAYER_SIDE,
        "the shorter side stops at the minimum"
    );

    let mut clamped = editor(100, 100);
    let id = add_layer(&mut clamped, rect([0.0, 0.0], [20.0, 10.0]));
    clamped.begin_layer_drag(id, LayerGrip::Corner(Corner::BottomRight), [20.0, 10.0]);
    clamped.update_layer_drag([20_000.0, 20_000.0]);
    assert!(
        clamped
            .finish_layer_drag()
            .expect("the clamped resize commits")
    );
    let clamped_rect = clamped
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert_eq!(clamped_rect.max[0], MAX_IMAGE_DIM as f32);
    assert!(clamped.document.width() <= MAX_IMAGE_DIM);
}

#[test]
fn test_layer_drag_release_adjusts_pan_for_signed_refit_offset() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(1.0);
    let id = add_layer(&mut state, rect([20.0, 20.0], [40.0, 40.0]));
    assert_eq!(state.pan, [0.0, 0.0]);

    state.begin_layer_drag(id, LayerGrip::Body, [30.0, 30.0]);
    state.update_layer_drag([120.0, 30.0]);
    assert!(state.finish_layer_drag().expect("the move commits"));
    assert_eq!(
        [state.document.width(), state.document.height()],
        [130, 80],
        "the canvas grows right"
    );
    assert_eq!(
        state.pan,
        [15.0, 0.0],
        "the growth half-shift moves the view"
    );

    state.begin_layer_drag(id, LayerGrip::Body, [120.0, 30.0]);
    state.update_layer_drag([30.0, 30.0]);
    assert!(state.finish_layer_drag().expect("the move back commits"));
    assert_eq!(
        [state.document.width(), state.document.height()],
        [100, 80],
        "the canvas shrinks back"
    );
    assert_eq!(
        state.pan,
        [0.0, 0.0],
        "the shrink half-shift moves the view back"
    );
}

#[test]
fn test_paste_clipboard_image_centers_in_viewport_and_opens_panel() {
    let mut state = editor(200, 150);
    state.set_window_scale_factor(1.0);
    state.set_last_canvas_size([100.0, 100.0]);
    state.pan = [0.0, 0.0];
    state.zoom = 1.0;
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [0.0, 0.0],
            current: [10.0, 10.0],
        },
        drag: Some(CropDrag::New { anchor: [0.0, 0.0] }),
    });
    state.layers_panel_open = false;

    let pasted = RgbaImage::from_pixel(20, 10, Rgba([200, 10, 10, 255]));
    state
        .paste_clipboard_image(pasted)
        .expect("the clipboard image is added");

    assert!(
        state.active_draft.is_none(),
        "the paste cancels the live draft"
    );
    assert_eq!(state.active_tool, ToolKind::Select);
    assert_eq!(state.document.layers().len(), 2);
    let id = state.document.layers().last().expect("the pasted layer").id;
    assert_eq!(state.selection, Some(SelectedItem::Layer(id)));
    assert!(state.layers_panel_open, "two layers open the panel");
    let pasted_rect = state
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert_eq!(
        pasted_rect.min,
        [90.0, 70.0],
        "the image centers on (100, 75)"
    );
    assert_eq!(pasted_rect.max, [110.0, 80.0]);
}

#[test]
fn test_paste_clipboard_image_commits_an_open_text_draft() {
    let mut state = editor(200, 150);
    state.active_tool = ToolKind::Text;
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [10.0, 10.0],
            rotation_radians: 0.0,
        },
        content: "note".to_string(),
        editing: None,
        field_needs_reset: false,
    }));

    let pasted = RgbaImage::from_pixel(20, 10, Rgba([200, 10, 10, 255]));
    state
        .paste_clipboard_image(pasted)
        .expect("the clipboard image is added");

    assert!(
        matches!(
            state.document.annotations.as_slice(),
            [Annotation::Text { content, .. }] if content == "note"
        ),
        "the label typed during the clipboard read survives the paste"
    );
    assert_eq!(state.document.layers().len(), 2);
}

#[test]
fn test_hide_selected_layer_clears_selection_and_guards_last_visible() {
    let mut state = editor(200, 150);
    let base = state.document.layers()[0].id;
    let id = add_layer(&mut state, rect([200.0, 0.0], [220.0, 150.0]));
    state.select_layer(id);
    assert_eq!(state.selection, Some(SelectedItem::Layer(id)));

    state
        .toggle_layer_visibility(id)
        .expect("hiding one of two visible layers succeeds");
    assert_eq!(state.selection, None, "hiding the selected layer clears it");
    assert_eq!(
        [state.document.width(), state.document.height()],
        [200, 150]
    );

    state
        .toggle_layer_visibility(id)
        .expect("showing the layer succeeds");
    assert_eq!(
        [state.document.width(), state.document.height()],
        [220, 150],
        "the bounds come back"
    );

    state
        .toggle_layer_visibility(base)
        .expect("hiding one of two visible layers succeeds");
    let hidden = state.toggle_layer_visibility(id);
    assert!(
        matches!(hidden, Err(DocumentError::CannotHideLastVisibleLayer)),
        "the last visible layer cannot hide"
    );
    let removed = state.remove_layer(id);
    assert!(
        matches!(removed, Err(DocumentError::CannotRemoveLastVisibleLayer)),
        "the last visible layer cannot be removed"
    );
}

#[test]
fn test_crop_and_delete_to_one_layer_hide_panel_and_undo_reopens() {
    let mut state = editor(200, 150);
    add_layer(&mut state, rect([200.0, 0.0], [220.0, 150.0]));
    state.layers_panel_open = true;

    let id = state.document.layers().last().expect("the added layer").id;
    state.remove_layer(id).expect("the layer is removed");
    assert_eq!(state.document.layers().len(), 1);
    assert!(!state.layers_panel_open, "one layer hides the panel");
    assert!(state.undo(), "the removal is undoable");
    assert_eq!(state.document.layers().len(), 2);
    assert!(state.layers_panel_open, "undo restores the panel");

    let mut cropped = editor(200, 150);
    add_layer(&mut cropped, rect([200.0, 0.0], [220.0, 150.0]));
    cropped.layers_panel_open = true;
    cropped.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [0.0, 0.0],
            current: [220.0, 150.0],
        },
        drag: None,
    });
    cropped.confirm_crop().expect("the crop succeeds");
    assert_eq!(cropped.document.layers().len(), 1);
    assert!(
        !cropped.layers_panel_open,
        "a crop to one layer hides the panel"
    );
    assert!(cropped.undo(), "the crop is undoable");
    assert_eq!(cropped.document.layers().len(), 2);
    assert!(cropped.layers_panel_open, "undo restores the panel");
}

#[test]
fn test_layer_body_hit_prefers_the_topmost_overlapping_layer() {
    let mut state = editor(100, 80);
    let base = state.document.layers()[0].id;
    let top = add_layer(&mut state, rect([20.0, 20.0], [80.0, 60.0]));
    state.selection = Some(SelectedItem::Layer(base));

    let hit = state
        .layer_target_at([50.0, 40.0], 5.0)
        .expect("a layer is hit");

    assert!(
        matches!(hit, (id, LayerGrip::Body) if id == top),
        "the topmost visible body wins even when a lower layer is selected"
    );
}

#[test]
fn test_select_tool_keeps_the_minimum_resize_when_dragged_past_the_anchor() {
    let mut state = editor(200, 200);
    let id = add_layer(&mut state, rect([50.0, 50.0], [90.0, 70.0]));

    state.begin_layer_drag(id, LayerGrip::Corner(Corner::BottomRight), [90.0, 70.0]);
    state.update_layer_drag([10.0, 10.0]);
    assert!(state.finish_layer_drag().expect("the resize commits"));

    let resized = state
        .document
        .layer_by_id(id)
        .expect("the layer stays")
        .rect;
    assert_eq!(
        resized.min,
        [50.0, 50.0],
        "the opposite corner stays anchored"
    );
    assert_eq!(
        resized.width(),
        32.0,
        "dragging past the anchor stops at the minimum instead of growing"
    );
    assert_eq!(resized.height(), 16.0);
}

#[test]
fn test_paste_clipboard_image_snaps_edges_to_whole_pixels() {
    let mut state = editor(101, 80);
    state.set_window_scale_factor(1.0);
    state.set_last_canvas_size([101.0, 80.0]);
    state.pan = [0.0, 0.0];
    state.zoom = 1.0;

    state
        .paste_clipboard_image(RgbaImage::from_pixel(100, 60, Rgba([1, 2, 3, 255])))
        .expect("a fitting image pastes");

    let pasted = state.document.layers().last().expect("the pasted layer");
    assert_eq!(pasted.rect.width(), 100.0);
    assert_eq!(pasted.rect.height(), 60.0);
    for edge in [pasted.rect.min, pasted.rect.max] {
        assert_eq!(edge[0].fract(), 0.0, "x edges are whole pixels");
        assert_eq!(edge[1].fract(), 0.0, "y edges are whole pixels");
    }
}

#[test]
fn test_paste_clipboard_image_reports_a_genuine_canvas_overflow() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(1.0);
    state.set_last_canvas_size([100.0, 100.0]);
    state.pan = [-8950.0, 0.0];
    state.zoom = 1.0;

    let result =
        state.paste_clipboard_image(RgbaImage::from_pixel(16384, 10, Rgba([1, 2, 3, 255])));

    assert!(
        matches!(result, Err(DocumentError::CanvasTooLarge { .. })),
        "a paste that cannot fit reports the limit"
    );
    assert!(
        matches!(state.notice, Some(EditorNotice::Error { .. })),
        "the overflow reaches the editor status"
    );
    assert_eq!(state.document.layers().len(), 1);
}

#[test]
fn test_collapsed_layers_panel_stays_collapsed_through_undo_and_history() {
    let mut state = editor(100, 80);
    add_layer(&mut state, rect([10.0, 10.0], [20.0, 20.0]));
    add_layer(&mut state, rect([30.0, 30.0], [40.0, 40.0]));
    assert_eq!(state.document.layers().len(), 3);
    state.layers_panel_open = false;

    state
        .document
        .apply(EditCommand::AddAnnotation(arrow([5.0, 5.0], [15.0, 5.0])))
        .expect("the annotation is added");
    assert!(state.undo());
    assert!(
        !state.layers_panel_open,
        "an annotation undo keeps the panel collapsed"
    );
    assert!(state.redo());
    assert!(
        !state.layers_panel_open,
        "an annotation redo keeps the panel collapsed"
    );

    let removed = state.document.layers().last().expect("a layer").id;
    state.remove_layer(removed).expect("the layer is removed");
    assert_eq!(state.document.layers().len(), 2);
    assert!(
        !state.layers_panel_open,
        "removing a layer while two remain keeps the panel collapsed"
    );
}
