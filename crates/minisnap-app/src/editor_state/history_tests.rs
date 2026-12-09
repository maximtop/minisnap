use super::super::test_helpers::{close_point, editor, editor_with_annotations, text_annotation};
use super::super::{ArrowDraft, CropDraft, CropDrag, HighlightDraft, ToolKind, ViewportTransform};
use super::*;
use crate::editor_state::SelectedItem;
use minisnap_core::document::{Annotation, CropRect, EditCommand};

#[test]
fn test_annotation_undo_and_redo_keep_texture_revision() {
    let mut state = editor(64, 48);
    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [4.0, 4.0],
            content: "note".to_string(),
            color: [33, 33, 33, 255],
            font_size: 16.0,
            rotation_radians: 0.0,
        }))
        .expect("the text annotation is added");
    let revision = state.texture_key().revision;

    assert!(state.undo(), "the annotation undo applies");
    assert!(state.document.annotations.is_empty());
    assert_eq!(
        state.texture_key().revision,
        revision,
        "an annotation undo must not upload the unchanged pixels"
    );

    assert!(state.redo(), "the annotation redo applies");
    assert_eq!(state.document.annotations.len(), 1);
    assert_eq!(
        state.texture_key().revision,
        revision,
        "an annotation redo must not upload the unchanged pixels"
    );
}

#[test]
fn test_crop_and_resize_undo_and_redo_bump_texture_revision() {
    let mut state = editor(64, 48);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [0.0, 0.0],
            current: [32.0, 24.0],
        },
        drag: None,
    });
    state.confirm_crop().expect("the crop succeeds");
    let cropped = state.texture_key().revision;
    assert_eq!(cropped, 1);

    assert!(state.undo(), "the crop undo applies");
    assert_eq!(
        state.texture_key().revision,
        cropped + 1,
        "a crop undo rebuilds the pixels and must upload them"
    );
    assert!(state.redo(), "the crop redo applies");
    assert_eq!(
        state.texture_key().revision,
        cropped + 2,
        "a crop redo rebuilds the pixels and must upload them"
    );

    state.open_resize_popover();
    state.update_resize_width("40".to_string());
    state.apply_resize().expect("a valid resize succeeds");
    let resized = state.texture_key().revision;
    assert_eq!(resized, cropped + 3);

    assert!(state.undo(), "the resize undo applies");
    assert_eq!(
        state.texture_key().revision,
        resized + 1,
        "a resize undo rebuilds the pixels and must upload them"
    );
    assert!(state.redo(), "the resize redo applies");
    assert_eq!(
        state.texture_key().revision,
        resized + 2,
        "a resize redo rebuilds the pixels and must upload them"
    );
}

#[test]
fn test_undo_commits_open_text_edit_before_undoing() {
    let first = text_annotation([10.0, 10.0], "first", 0.0);
    let second = text_annotation([40.0, 60.0], "second", 0.0);
    let mut state = editor_with_annotations(vec![first, second.clone()]);
    state.selection = Some(SelectedItem::Annotation(0));
    assert!(
        state
            .delete_selection()
            .expect("the first label is removed")
    );

    assert!(state.begin_text_edit(0));
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "edited".to_string();
    }
    state.undo();
    state.commit_text();

    assert_eq!(
        state.document.annotations,
        vec![second],
        "the edit must commit before undo, so the delayed focus-loss commit cannot hit another label"
    );
}

#[test]
fn test_undo_and_redo_keep_an_original_pixel_in_place_after_left_top_growth() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(2.0);
    state.set_zoom(0.75);
    state.pan = [13.0, -7.0];

    let canvas_origin = [10.0, 20.0];
    let canvas_size = [900.0, 600.0];
    let old = [state.document.width(), state.document.height()];
    let before = ViewportTransform::new(canvas_origin, canvas_size, old, 0.75, state.pan, 2.0);

    assert!(state.commit_annotation(Annotation::Arrow {
        start: [-20.4, -10.6],
        end: [40.0, 30.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));

    let new = [state.document.width(), state.document.height()];
    let offset = [new[0] - old[0], new[1] - old[1]];
    let grown = ViewportTransform::new(canvas_origin, canvas_size, new, 0.75, state.pan, 2.0);
    let point = [12.5, 9.25];
    let shifted = [point[0] + offset[0] as f32, point[1] + offset[1] as f32];
    close_point(
        before.image_to_screen(point),
        grown.image_to_screen(shifted),
        "the growth keeps the original pixel in place",
    );

    let revision = state.texture_key().revision;
    assert!(state.undo());
    assert_eq!(state.texture_key().revision, revision + 1);
    assert_eq!([state.document.width(), state.document.height()], old);
    let after_undo = ViewportTransform::new(canvas_origin, canvas_size, old, 0.75, state.pan, 2.0);
    close_point(
        before.image_to_screen(point),
        after_undo.image_to_screen(point),
        "undo must keep the original pixel in place",
    );
    close_point(
        grown.image_to_screen(shifted),
        after_undo.image_to_screen(point),
        "undo must not move the old pixels",
    );

    assert!(state.redo());
    let after_redo = ViewportTransform::new(canvas_origin, canvas_size, new, 0.75, state.pan, 2.0);
    close_point(
        before.image_to_screen(point),
        after_redo.image_to_screen(shifted),
        "redo must keep the original pixel in place",
    );
    close_point(
        grown.image_to_screen(shifted),
        after_redo.image_to_screen(shifted),
        "redo must restore the grown view",
    );
}

#[test]
fn test_undo_of_right_only_growth_does_not_jump() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(2.0);
    state.set_zoom(0.6);
    state.pan = [-9.0, 4.0];

    let canvas_origin = [0.0, 0.0];
    let canvas_size = [900.0, 600.0];
    let before = ViewportTransform::new(canvas_origin, canvas_size, [100, 80], 0.6, state.pan, 2.0);

    assert!(state.commit_annotation(Annotation::Arrow {
        start: [40.0, 40.0],
        end: [140.0, 40.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));

    let grown = ViewportTransform::new(canvas_origin, canvas_size, [142, 80], 0.6, state.pan, 2.0);
    let point = [25.5, 12.75];
    close_point(
        before.image_to_screen(point),
        grown.image_to_screen(point),
        "right-only growth keeps the original pixel in place",
    );

    assert!(state.undo());
    assert_eq!((state.document.width(), state.document.height()), (100, 80));
    let after_undo =
        ViewportTransform::new(canvas_origin, canvas_size, [100, 80], 0.6, state.pan, 2.0);
    close_point(
        grown.image_to_screen(point),
        after_undo.image_to_screen(point),
        "undo must not jump sideways after right-only growth",
    );
    close_point(
        before.image_to_screen(point),
        after_undo.image_to_screen(point),
        "undo must restore the original view",
    );

    assert!(state.redo());
    let after_redo =
        ViewportTransform::new(canvas_origin, canvas_size, [142, 80], 0.6, state.pan, 2.0);
    close_point(
        before.image_to_screen(point),
        after_redo.image_to_screen(point),
        "redo must keep the original pixel in place",
    );
}

#[test]
fn test_undo_and_redo_shift_an_open_crop_draft() {
    let mut state = editor(100, 80);
    state.set_window_scale_factor(2.0);
    state.set_zoom(0.75);
    state.pan = [13.0, -7.0];

    assert!(state.commit_annotation(Annotation::Arrow {
        start: [-20.4, -10.6],
        end: [40.0, 30.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));

    let old = [100, 80];
    let new = [state.document.width(), state.document.height()];
    let offset = [new[0] - old[0], new[1] - old[1]];
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [offset[0] as f32 + 10.0, offset[1] as f32 + 10.0],
            current: [offset[0] as f32 + 30.0, offset[1] as f32 + 20.0],
        },
        drag: None,
    });

    assert!(state.undo());
    match &state.active_draft {
        Some(ActiveDraft::Crop { draft, .. }) => {
            close_point(draft.anchor, [10.0, 10.0], "undo shifts the crop anchor");
            close_point(draft.current, [30.0, 20.0], "undo shifts the crop point");
        }
        other => panic!("the crop draft must stay open, got {other:?}"),
    }

    assert!(state.redo());
    match &state.active_draft {
        Some(ActiveDraft::Crop { draft, .. }) => {
            close_point(
                draft.anchor,
                [offset[0] as f32 + 10.0, offset[1] as f32 + 10.0],
                "redo shifts the crop anchor back",
            );
            close_point(
                draft.current,
                [offset[0] as f32 + 30.0, offset[1] as f32 + 20.0],
                "redo shifts the crop point back",
            );
        }
        other => panic!("the crop draft must stay open, got {other:?}"),
    }
}

#[test]
fn test_undo_drops_a_crop_selection_left_outside_the_image() {
    let mut state = editor(100, 80);
    assert!(state.commit_annotation(Annotation::Highlight {
        points: vec![[40.0, -10.0], [60.0, 5.0]],
        color: [255, 255, 0, 128],
        stroke_width: 1.0,
    }));
    let grown = [state.document.width(), state.document.height()];
    assert!(
        grown[1] > 80,
        "the stroke above the image must grow the canvas"
    );

    let selection = CropDraft {
        anchor: [40.0, 2.0],
        current: [60.0, 10.0],
    };
    assert_eq!(
        selection.to_crop_rect(grown[0], grown[1]),
        Some(CropRect {
            x: 40,
            y: 2,
            width: 20,
            height: 8,
        }),
        "the selection must sit inside the grown image before the undo"
    );

    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: selection,
        drag: None,
    });

    assert!(state.undo());
    assert!(
        state.active_draft.is_none(),
        "undoing the top growth moves the selection wholly above the image"
    );
    assert_eq!((state.document.width(), state.document.height()), (100, 80));
}

#[test]
fn test_undo_and_redo_refresh_the_resize_popover_fields() {
    let mut state = editor(100, 80);
    assert!(state.commit_annotation(Annotation::Arrow {
        start: [-20.4, -10.6],
        end: [40.0, 30.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));
    let grown = [state.document.width(), state.document.height()];

    state.open_resize_popover();
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!((draft.orig_width, draft.orig_height), (grown[0], grown[1]));

    assert!(state.undo());
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!(
        (
            draft.orig_width,
            draft.orig_height,
            draft.width_input.as_str(),
            draft.height_input.as_str()
        ),
        (100, 80, "100", "80"),
        "undo refreshes both the originals and the inputs"
    );

    assert!(state.redo());
    let draft = state.resize_popover.as_ref().expect("the popover is open");
    assert_eq!((draft.orig_width, draft.orig_height), (grown[0], grown[1]));
    assert_eq!(
        (draft.width_input.clone(), draft.height_input.clone()),
        (grown[0].to_string(), grown[1].to_string())
    );

    let mut growing = editor(100, 80);
    growing.open_resize_popover();
    assert!(growing.commit_annotation(Annotation::Arrow {
        start: [-20.4, -10.6],
        end: [40.0, 30.0],
        color: [255, 0, 0, 255],
        stroke_width: 4.0,
    }));
    let size = [growing.document.width(), growing.document.height()];
    let draft = growing
        .resize_popover
        .as_ref()
        .expect("the popover is open");
    assert_eq!((draft.orig_width, draft.orig_height), (size[0], size[1]));
    assert_eq!(
        (draft.width_input.clone(), draft.height_input.clone()),
        (size[0].to_string(), size[1].to_string()),
        "growth from an annotation refreshes the open popover"
    );
}

#[test]
fn test_undo_and_redo_cancel_in_progress_gestures() {
    let mut arrow_state = editor(100, 80);
    arrow_state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [10.0, 10.0],
            end: [40.0, 30.0],
            color: [255, 0, 0, 255],
            stroke_width: 4.0,
        }))
        .expect("the arrow is added");
    arrow_state.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [20.0, 20.0],
        end: [30.0, 30.0],
    }));
    assert!(arrow_state.undo());
    assert!(
        arrow_state.active_draft.is_none(),
        "undo cancels an arrow draft"
    );

    let mut highlight_state = editor(100, 80);
    highlight_state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Highlight {
            points: vec![[10.0, 10.0], [40.0, 10.0]],
            color: [255, 255, 0, 128],
            stroke_width: 4.0,
        }))
        .expect("the highlight is added");
    highlight_state.active_draft = Some(ActiveDraft::Highlight(HighlightDraft {
        points: vec![[20.0, 20.0], [30.0, 20.0]],
    }));
    assert!(highlight_state.undo());
    assert!(
        highlight_state.active_draft.is_none(),
        "undo cancels a highlight draft"
    );

    let mut crop_state = editor(100, 80);
    crop_state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [10.0, 10.0],
            end: [40.0, 30.0],
            color: [255, 0, 0, 255],
            stroke_width: 4.0,
        }))
        .expect("the arrow is added");
    crop_state.active_tool = ToolKind::Crop;
    crop_state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 10.0],
            current: [50.0, 50.0],
        },
        drag: Some(CropDrag::New {
            anchor: [10.0, 10.0],
        }),
    });
    assert!(crop_state.undo());
    assert!(
        matches!(
            crop_state.active_draft,
            Some(ActiveDraft::Crop { drag: None, .. })
        ),
        "undo ends a crop handle drag but keeps the selection"
    );
}
